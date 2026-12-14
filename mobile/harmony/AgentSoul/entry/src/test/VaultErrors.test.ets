// 本地单测（hypium，src/test 下的 Local Test，不参与 assembleHap）：数据密钥解包失败的分类。
// 要跑需要工程级 devDependencies 里有 @ohos/hypium（DevEco 新建工程默认带），然后 hvigorw test。
import { describe, expect, it } from '@ohos/hypium';
import {
  HUKS_ERR_CRYPTO_FAIL,
  HUKS_ERR_ITEM_NOT_EXIST,
  HUKS_ERR_KEY_AUTH_PERMANENTLY_INVALIDATED,
  VaultFailure,
  classifyVaultFailure
} from '../main/ets/engine/VaultErrors';

// HUKS 的可重试错误码（API 12 HuksExceptionErrCode）
const HUKS_ERR_COMMUNICATION_FAIL: number = 12000005;
const HUKS_ERR_SESSION_LIMIT: number = 12000010;
const HUKS_ERR_INSUFFICIENT_MEMORY: number = 12000014;

export default function vaultErrorsTest() {
  describe('VaultErrors', () => {
    it('unrecoverable_only_for_certain_cases', 0, () => {
      // 包装密钥不存在、加解密失败、密钥永久失效：确定不可恢复，才重建
      expect(classifyVaultFailure(HUKS_ERR_ITEM_NOT_EXIST, false)).assertEqual(VaultFailure.Unrecoverable);
      expect(classifyVaultFailure(HUKS_ERR_CRYPTO_FAIL, false)).assertEqual(VaultFailure.Unrecoverable);
      expect(classifyVaultFailure(HUKS_ERR_KEY_AUTH_PERMANENTLY_INVALIDATED, false)).assertEqual(VaultFailure.Unrecoverable);
      // 文件格式坏了：不管错误码是什么
      expect(classifyVaultFailure(undefined, true)).assertEqual(VaultFailure.Unrecoverable);
      expect(classifyVaultFailure(HUKS_ERR_COMMUNICATION_FAIL, true)).assertEqual(VaultFailure.Unrecoverable);
    });

    it('transient_and_unknown_are_retryable', 0, () => {
      // 暂时性的：不动旧文件，可以重试
      expect(classifyVaultFailure(HUKS_ERR_COMMUNICATION_FAIL, false)).assertEqual(VaultFailure.Retryable);
      expect(classifyVaultFailure(HUKS_ERR_SESSION_LIMIT, false)).assertEqual(VaultFailure.Retryable);
      expect(classifyVaultFailure(HUKS_ERR_INSUFFICIENT_MEMORY, false)).assertEqual(VaultFailure.Retryable);
      // 不是 HUKS 报的（文件读写等）和不认识的错误码：一律可重试，绝不重建
      expect(classifyVaultFailure(undefined, false)).assertEqual(VaultFailure.Retryable);
      expect(classifyVaultFailure(201, false)).assertEqual(VaultFailure.Retryable);
      expect(classifyVaultFailure(-1, false)).assertEqual(VaultFailure.Retryable);
    });
  });
}
