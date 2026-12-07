/**
 * 契约版本协商（HPA §4.4）—— 从 contract.mjs 拆出，守 §9.1 每文件 400 行
 *
 * 精确匹配白名单，不做 semver 区间：契约是"数据形状 + 校验函数"，
 * 形状一变就是破坏性变更，不存在"向后兼容的 1.0.1"。
 * 零 I/O、零外部依赖。
 */

import { HPA_VERSION, SUPPORTED_SPC, CURRENT_SPC, ERROR_CODES } from './contract-codes.mjs';

/** 某个 spc 是否在宿主支持集内（精确匹配）。 */
export function isSpcSupported(spc) {
  return SUPPORTED_SPC.includes(String(spc));
}

/**
 * 契约版本协商（HPA §4.4）。永不抛异常。
 * @param {*} rawSpc 插件声明的 spc（可为 undefined）
 * @returns {{ok:true,version:string,defaulted:boolean}|{ok:false,code:string,detail:object}}
 */
export function negotiateSpc(rawSpc) {
  if (rawSpc === undefined || rawSpc === null || rawSpc === '') {
    return { ok: true, version: CURRENT_SPC, defaulted: true };
  }
  const v = String(rawSpc);
  if (isSpcSupported(v)) return { ok: true, version: v, defaulted: false };
  return {
    ok: false,
    code: ERROR_CODES.SPC_VERSION_UNSUPPORTED,
    detail: {
      requested: v,
      supported: SUPPORTED_SPC.slice(),
      reason: compareVersion(v, HPA_VERSION) > 0 ? 'too-new' : 'unsupported',
    },
  };
}

/** 比较两段式版本号（1.0 vs 2.1）；返回 -1/0/1 */
function compareVersion(a, b) {
  const pa = String(a).split('.').map((x) => parseInt(x, 10) || 0);
  const pb = String(b).split('.').map((x) => parseInt(x, 10) || 0);
  const n = Math.max(pa.length, pb.length);
  for (let i = 0; i < n; i++) {
    const x = pa[i] || 0;
    const y = pb[i] || 0;
    if (x !== y) return x < y ? -1 : 1;
  }
  return 0;
}
