/**
 * Normalize a local filesystem path for case-insensitive and separator-agnostic comparison on Windows.
 */
export function normalizePath(p: string): string {
  return p
    .trim()
    .replace(/^\\\\\?\\/, "")
    .replace(/\\/g, "/")
    .replace(/\/+$/, "")
    .toLowerCase();
}
