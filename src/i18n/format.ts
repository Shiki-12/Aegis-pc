/**
 * Tiny `{placeholder}` interpolator for translation strings.
 * Keeps en.ts / id.ts as plain string maps so the i18n parity script can parse them.
 */
export function formatMessage(
  template: string,
  vars: Record<string, string | number>,
): string {
  return template.replace(/\{(\w+)\}/g, (match, key: string) =>
    Object.prototype.hasOwnProperty.call(vars, key) ? String(vars[key]) : match,
  );
}
