// 数据密钥解包失败时怎么办（报告 android-port/parity/dsh-Go解析.md §5.2）。纯逻辑，不依赖系统接口，方便单测。
//
// 只有确定不可恢复才重建（旧文件改名留底，已存的 Key 要重新输入）：
// - 包装密钥不存在（HUKS 12000011）：真的丢了；
// - 加解密失败（HUKS 12000006）：文件被改过或者密钥不对；
// - 密钥永久失效（HUKS 12000007）；
// - 文件格式坏了（版本、长度对不上，解出来不是 32 字节）。
// 其余一律当作可重试：HUKS 通信失败（12000005）、会话数超限（12000010）、内存不足、文件读写出错，以及不认识的错误。
// 这时旧文件原样保留，这次不打开引擎，界面说明原因、给「重试」，不悄悄作废用户存过的 Key。

/** HUKS 错误码（API 12，@ohos.security.huks 的 HuksExceptionErrCode）。 */
export const HUKS_ERR_CRYPTO_FAIL: number = 12000006;
export const HUKS_ERR_KEY_AUTH_PERMANENTLY_INVALIDATED: number = 12000007;
export const HUKS_ERR_ITEM_NOT_EXIST: number = 12000011;

export enum VaultFailure {
  /** 暂时性的或不认识的：不动旧文件，可以重试。 */
  Retryable = 1,
  /** 确定不可恢复：旧文件改名留底，重建。 */
  Unrecoverable = 2
}

/**
 * @param huksCode 失败的 HUKS 错误码；不是 HUKS 报的错（比如文件读写）传 undefined。
 * @param formatBroken 文件格式坏了（版本、长度不对，解出来不是 32 字节）。
 */
export function classifyVaultFailure(huksCode: number | undefined, formatBroken: boolean): VaultFailure {
  if (formatBroken) {
    return VaultFailure.Unrecoverable;
  }
  if (huksCode === HUKS_ERR_ITEM_NOT_EXIST ||
    huksCode === HUKS_ERR_CRYPTO_FAIL ||
    huksCode === HUKS_ERR_KEY_AUTH_PERMANENTLY_INVALIDATED) {
    return VaultFailure.Unrecoverable;
  }
  return VaultFailure.Retryable;
}

/** 文件格式坏了（版本、长度不对，解出来不是 32 字节）。 */
export class VaultFormatError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'VaultFormatError';
  }
}
