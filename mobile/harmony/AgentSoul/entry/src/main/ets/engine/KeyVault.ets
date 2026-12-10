// 数据密钥的保管（UI-CONTRACT §1.16 的「内存密钥加密器」要的那 32 字节）。
// - 第一次运行：随机生成 32 字节数据密钥，用 HUKS 里的 AES-256 包装密钥加密后存进应用文件 datakey.bin；
// - 以后每次启动：用 HUKS 解开，交给 memoryKeyCipher(dataKey)，再交给 SoulEngine.open；
// - 解不开（包装密钥没了、文件被改坏）：把旧文件改名留底，重新生成一把。已经存的 API Key 会解不开，
//   引擎据此标成「需要重新输入」，和安卓 Keystore 被清空时的表现一致，不会悄悄丢数据以外的东西。
// 包装密钥不出 HUKS；数据密钥只在内存里待到交给 Rust。
import huks from '@ohos.security.huks';
import fs from '@ohos.file.fs';
import cryptoFramework from '@ohos.security.cryptoFramework';

const WRAP_ALIAS: string = 'agentsoul.datakey.wrap';
const FILE_NAME: string = 'datakey.bin';
const FORMAT_VERSION: number = 1;
const IV_LEN: number = 16;
const KEY_LEN: number = 32;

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

async function wrapKeyExists(): Promise<boolean> {
  const opts: huks.HuksOptions = { properties: genProps() };
  try {
    return await huks.isKeyItemExist(WRAP_ALIAS, opts);
  } catch (e) {
    // 12000011：不存在
    return false;
  }
}

async function ensureWrapKey(): Promise<void> {
  if (await wrapKeyExists()) {
    return;
  }
  const opts: huks.HuksOptions = { properties: genProps() };
  await huks.generateKeyItem(WRAP_ALIAS, opts);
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

async function unwrap(path: string): Promise<Uint8Array> {
  const all = readFile(path);
  if (all.length < 1 + IV_LEN + 16 || all[0] !== FORMAT_VERSION) {
    throw new Error('数据密钥文件格式不对');
  }
  const iv = all.slice(1, 1 + IV_LEN);
  const ct = all.slice(1 + IV_LEN);
  const key = await crypt(huks.HuksKeyPurpose.HUKS_KEY_PURPOSE_DECRYPT, iv, ct);
  if (key.length !== KEY_LEN) {
    throw new Error('数据密钥长度不对');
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

/** 数据密钥的结果。replaced 为 true：旧的解不开，换了一把新的，存过的 API Key 要重新输入。 */
export interface DataKey {
  key: Uint8Array;
  replaced: boolean;
}

/** 取数据密钥：有就用 HUKS 解开，没有就生成一把、包好存起来。filesDir 是 UIAbilityContext.filesDir。 */
export async function loadOrCreateDataKey(filesDir: string): Promise<DataKey> {
  await ensureWrapKey();
  const path = `${filesDir}/${FILE_NAME}`;
  if (!fs.accessSync(path)) {
    const fresh: DataKey = { key: await createAndStore(path), replaced: false };
    return fresh;
  }
  try {
    const ok: DataKey = { key: await unwrap(path), replaced: false };
    return ok;
  } catch (e) {
    // 解不开：旧文件改名留底，再生成一把新的
    fs.renameSync(path, `${path}.corrupt-${Date.now()}`);
    const replaced: DataKey = { key: await createAndStore(path), replaced: true };
    return replaced;
  }
}
