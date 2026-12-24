/** Download sizes, the way shops and browsers count them. */
export function gigabytes(bytes: number): string {
  return bytes < 1e9 ? `${Math.round(bytes / 1e6)} MB` : `${(bytes / 1e9).toFixed(1)} GB`;
}

/** Memory of the graphics card, the way its maker counts it. */
export const cardMemory = (megabytes: number): string => (megabytes / 1024).toFixed(1);
