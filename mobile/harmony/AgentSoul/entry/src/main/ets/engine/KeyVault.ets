// 数据密钥的保管（UI-CONTRACT §1.16 的「内存密钥加密器」要的那 32 字节）。
// - 第一次运行：随机生成 32 字节数据密钥，用 HUKS 里的 AES-256 包装密钥加密后存进应用文件 datakey.bin；
// - 以后每次启动：用 HUKS 解开，交给 memoryKeyCipher(dataKey)，再交给 SoulEngine.open；
// - 解不开时按 VaultErrors.classifyVaultFailure 分类（报告 dsh-Go解析.md §5.2）：
//   - 确定不可恢复（包装密钥不存在、密文校验失败、密钥永久失效、文件格式坏）：旧文件改名留底，重新生成一把，
//     返回 replaced = true。已存的 API Key 会解不开，引擎据此标成「需要重新输入」，界面会提示；
//   - 其余（HUKS 暂时出错、文件读写出错、不认识的错误）：旧文件和包装密钥一律不动，抛可重试的错误，
//     这次不打开引擎，界面说明原因、给「重试」。不因为一次暂时性故障作废用户存过的 Key。
// - 「查包装密钥在不在 → 不在就生成」这一段串行执行，并且只有 HUKS 明确回答「不存在」才生成，
//   免得暂时性故障或并发首启把已有的包装密钥覆盖掉（API 12 没有 KEY_OVERRIDE）。
// 包装密钥不出 HUKS；数据密钥只在内存里待到交给 Rust。
import huks from '@ohos.security.huks';
import fs from '@ohos.file.fs';
import cryptoFramework from '@ohos.security.cryptoFramework';
import { BusinessError } from '@ohos.base';
import { EngineError } from './EngineApi';
import {
  HUKS_ERR_ITEM_NOT_EXIST,
  VaultFailure,
  VaultFormatError,
  classifyVaultFailure
} from './VaultErrors';

const WRAP_ALIAS: string = 'agentsoul.datakey.wrap';
const FILE_NAME: string = 'datakey.bin';
const FORMAT_VERSION: number = 1;
const IV_LEN: number = 16;
const KEY_LEN: number = 32;

/** 可重试错误的代码（界面据此给「重试」）。 */
export const KEYVAULT_RETRYABLE: string = 'KEYVAULT_RETRYABLE';

function genProps(): huks.HuksParam[] {
  const props: huks.HuksParam[] = [
    { tag: huks.HuksTag.HUKS_TAG_ALGORITHM, value: huks.HuksKeyAlg.HUKS_ALG_AES },
    { tag: huks.HuksTag.HUKS_TAG_KEY_SIZE, value: huks.HuksKeySize.HUKS_AES_KEY_SIZE_256 },
    {
      tag: huks.HuksTag.HUKS_TAG_PURPOSE,
      value: huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_ENCRYPT | huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_DECRYPT
    },
    { tag: huks.HuksTag.HUKS_TAG_PADDING, value: huks.HuksKeyPadding.HUKS_PADDING_PKCS7 },
    { tag: huks.HuksTag.HUKS_TAG_BLOCK_MODE, value: huks.HuksCipherMode.HUKS_MODE_CBC }
  ];
  return props;
}

function cryptProps(purpose: huks.HuksKeyPurpose, iv: Uint8Array): huks.HuksParam[] {
  const props: huks.HuksParam[] = [
    { tag: huks.HuksTag.HUKS_TAG_ALGORITHM, value: huks.HuksKeyAlg.HUKS_ALG_AES },
    { tag: huks.HuksTag.HUKS_TAG_KEY_SIZE, value: huks.HuksKeySize.HUKS_AES_KEY_SIZE_256 },
    { tag: huks.HuksTag.HUKS_TAG_PURPOSE, value: purpose },
    { tag: huks.HuksTag.HUKS_TAG_PADDING, value: huks.HuksKeyPadding.HUKS_PADDING_PKCS7 },
    { tag: huks.HuksTag.HUKS_TAG_BLOCK_MODE, value: huks.HuksCipherMode.HUKS_MODE_CBC },
    { tag: huks.HuksTag.HUKS_TAG_IV, value: iv }
  ];
  return props;
}

/** 取 HUKS / 系统接口抛的错误码；不是 BusinessError 就是 undefined。 */
function errorCode(e: Error): number | undefined {
  const code = (e as BusinessError).code;
  return typeof code === 'number' ? code : undefined;
}

/** 可重试的错误：旧文件不动，这次不打开引擎。 */
function retryable(stage: string, e: Error): EngineError {
  const code = errorCode(e);
  const which = code !== undefined ? `（错误码 ${code}）` : '';
  return new EngineError(
    `密钥柜暂时打不开：${stage}${which}。已存的 Key 没有动，可以点「重试」。${e.message}`,
    KEYVAULT_RETRYABLE
  );
}

/** 包装密钥在不在。只有 HUKS 明确说「不存在」才返回 false；别的错误一律可重试，绝不当成不存在。 */
async function wrapKeyExists(): Promise<boolean> {
  const opts: huks.HuksOptions = { properties: genProps() };
  try {
    return await huks.isKeyItemExist(WRAP_ALIAS, opts);
  } catch (e) {
    if (errorCode(e as Error) === HUKS_ERR_ITEM_NOT_EXIST) {
      return false;
    }
    throw retryable('查包装密钥失败', e as Error);
  }
}

/** 没有包装密钥就生成一把（调用方已经串行化）。 */
async function ensureWrapKey(): Promise<void> {
  if (await wrapKeyExists()) {
    return;
  }
  const opts: huks.HuksOptions = { properties: genProps() };
  try {
    await huks.generateKeyItem(WRAP_ALIAS, opts);
  } catch (e) {
    throw retryable('生成包装密钥失败', e as Error);
  }
}

async function crypt(purpose: huks.HuksKeyPurpose, iv: Uint8Array, data: Uint8Array): Promise<Uint8Array> {
  const initOpts: huks.HuksOptions = { properties: cryptProps(purpose, iv) };
  const session = await huks.initSession(WRAP_ALIAS, initOpts);
  const finishOpts: huks.HuksOptions = { properties: cryptProps(purpose, iv), inData: data };
  const r = await huks.finishSession(session.handle, finishOpts);
  if (r.outData === undefined) {
    throw new Error('HUKS 没有返回数据');
  }
  return r.outData;
}

async function randomBytes(n: number): Promise<Uint8Array> {
  const rnd = cryptoFramework.createRandom();
  const blob = await rnd.generateRandom(n);
  return blob.data;
}

function readFile(path: string): Uint8Array {
  const size = fs.statSync(path).size;
  const file = fs.openSync(path, fs.OpenMode.READ_ONLY);
  try {
    const buf = new ArrayBuffer(size);
    fs.readSync(file.fd, buf);
    return new Uint8Array(buf);
  } finally {
    fs.closeSync(file);
  }
}

/** 原子写：先写临时文件、落盘，再改名。 */
function writeFileAtomic(path: string, data: Uint8Array): void {
  const tmp = `${path}.tmp`;
  const file = fs.openSync(tmp, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
  try {
    const copy = new Uint8Array(data.length);
    copy.set(data, 0);
    fs.writeSync(file.fd, copy.buffer);
    fs.fsyncSync(file.fd);
  } finally {
    fs.closeSync(file);
  }
  fs.renameSync(tmp, path);
}

/** 解开数据密钥。格式问题抛 VaultFormatError，其余原样抛出（由调用方分类）。 */
async function unwrap(path: string): Promise<Uint8Array> {
  const all = readFile(path);
  if (all.length < 1 + IV_LEN + 16 || all[0] !== FORMAT_VERSION) {
    throw new VaultFormatError('数据密钥文件格式不对');
  }
  const iv = all.slice(1, 1 + IV_LEN);
  const ct = all.slice(1 + IV_LEN);
  const key = await crypt(huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_DECRYPT, iv, ct);
  if (key.length !== KEY_LEN) {
    key.fill(0);
    throw new VaultFormatError('解出来的数据密钥长度不对');
  }
  return key;
}

async function createAndStore(path: string): Promise<Uint8Array> {
  const key = await randomBytes(KEY_LEN);
  const iv = await randomBytes(IV_LEN);
  const ct = await crypt(huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_ENCRYPT, iv, key);
  const out = new Uint8Array(1 + IV_LEN + ct.length);
  out[0] = FORMAT_VERSION;
  out.set(iv, 1);
  out.set(ct, 1 + IV_LEN);
  writeFileAtomic(path, out);
  return key;
}

/** 确定不可恢复：旧文件改名留底，重新生成一把。 */
async function rebuild(path: string): Promise<Uint8Array> {
  if (fs.accessSync(path)) {
    fs.renameSync(path, `${path}.corrupt-${Date.now()}`);
  }
  await ensureWrapKey();
  try {
    return await createAndStore(path);
  } catch (e) {
    throw retryable('重新生成数据密钥失败', e as Error);
  }
}

/** 数据密钥的结果。replaced 为 true：旧的确定解不开，换了一把新的，存过的 API Key 要重新输入。 */
export interface DataKey {
  key: Uint8Array;
  replaced: boolean;
}

async function loadOrCreate(filesDir: string): Promise<DataKey> {
  const path = `${filesDir}/${FILE_NAME}`;
  // 第一次运行：没有数据密钥文件
  if (!fs.accessSync(path)) {
    await ensureWrapKey();
    try {
      const fresh: DataKey = { key: await createAndStore(path), replaced: false };
      return fresh;
    } catch (e) {
      throw retryable('生成数据密钥失败', e as Error);
    }
  }
  // 有文件但包装密钥确实没了：文件再也解不开
  if (!(await wrapKeyExists())) {
    const r: DataKey = { key: await rebuild(path), replaced: true };
    return r;
  }
  try {
    const ok: DataKey = { key: await unwrap(path), replaced: false };
    return ok;
  } catch (e) {
    const err = e as Error;
    const kind = classifyVaultFailure(errorCode(err), err instanceof VaultFormatError);
    if (kind === VaultFailure.Retryable) {
      throw retryable('解开数据密钥失败', err);
    }
    const r: DataKey = { key: await rebuild(path), replaced: true };
    return r;
  }
}

let inFlight: Promise<DataKey> | null = null;

/**
 * 取数据密钥：有就用 HUKS 解开，没有就生成一把、包好存起来。filesDir 是 UIAbilityContext.filesDir。
 * 同一时刻只跑一份（单飞），防止并发首启时两边各生成一把、互相覆盖。
 */
export function loadOrCreateDataKey(filesDir: string): Promise<DataKey> {
  if (inFlight !== null) {
    return inFlight;
  }
  const p = loadOrCreate(filesDir);
  inFlight = p;
  p.then(() => {
    inFlight = null;
  }, () => {
    inFlight = null;
  });
  return p;
}
