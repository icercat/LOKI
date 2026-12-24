// Files travel with a message as last lines of their own: `@` and the path
// where the host keeps them.

export interface HandedOver {
  path: string;
  name: string;
}

/** The host keeps them in a folder of this name. Other lines that begin with
 *  `@` are the user's own words. */
const LINE = /^@(.*[\\/]inbox[\\/].*[^\\/])$/;
/** A title is one short line, so a path in it may be cut off anywhere. */
const IN_TITLE = /\s@(?:.*[\\/]inbox[\\/].*|(?:[A-Za-z]:|\\)?[\\/].*…|(?:[A-Za-z]:?|\\)?…)$/;

const WITHOUT_WORDS = "看看這個檔案";

export const nameOf = (path: string): string => path.split(/[\\/]/).at(-1) || path;

/** The folder a file lies in, without its name. */
export const folderOf = (path: string): string =>
  path.slice(0, Math.max(0, path.length - nameOf(path).length)).replace(/(?<=.)[\\/]$/, "");

export function withFiles(text: string, paths: readonly string[]): string {
  if (paths.length === 0) return text;
  return [text.trim() || WITHOUT_WORDS, ...paths.map((path) => `@${path}`)].join("\n");
}

/** What the user wrote, and what came with it. */
export function splitFiles(message: string): { words: string; files: HandedOver[] } {
  const lines = message.trimEnd().split("\n");
  const last = lines.findLastIndex((line) => !LINE.test(line.trimEnd()));
  const files = lines.slice(last + 1).map((line) => {
    const path = line.trimEnd().slice(1);
    return { path, name: nameOf(path) };
  });
  if (files.length === 0) return { words: message, files };
  return { words: lines.slice(0, last + 1).join("\n").trimEnd(), files };
}

export const titleWords = (title: string): string => title.replace(IN_TITLE, "");
