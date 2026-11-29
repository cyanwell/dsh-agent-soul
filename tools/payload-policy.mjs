// Shared release-payload exclusions for source copies and package validation.
export function isDevelopmentResidualName(name) {
  return /\.bak.*$/i.test(name) || /^_(bloomtest|t3d)\.html$/i.test(name);
}
