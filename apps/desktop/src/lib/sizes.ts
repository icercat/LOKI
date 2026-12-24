/** Download sizes, the way shops and browsers count them. */
export function gigabytes(bytes: number): string {
  return bytes < 1e9 ? `${Math.round(bytes / 1e6)} MB` : `${(bytes / 1e9).toFixed(1)} GB`;
}

/** Memory of the graphics card, the way its maker counts it. */
export const cardMemory = (megabytes: number): string => (megabytes / 1024).toFixed(1);

/** A file the user hands over. */
export function fileSize(bytes: number): string {
  if (bytes < 1e6) return `${Math.max(1, Math.round(bytes / 1e3))} KB`;
  return `${(bytes / 1e6).toFixed(1)} MB`;
}
