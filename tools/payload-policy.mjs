// Shared release-payload exclusions for source copies and package validation.
export function isDevelopmentResidualName(name) {
  return (
    /\.bak.*$/i.test(name) ||
    /^_?tmp[-_.].*$/i.test(name) ||
    /^_(bloomtest|t3d)\.html$/i.test(name) ||
    /\.log$/i.test(name) ||
    /^config\.json$/i.test(name) ||
    /^token\.txt$/i.test(name)
  );
}
