import { plainText } from "../genui/parse";
import { cutSentences } from "./sentences";

/** A completed line supplied separately from the chat text. */
export interface DialogueLine {
  readonly display: string;
  readonly japanese: string;
}

export interface SpeechCue {
  readonly caption: string;
  readonly speech: string;
}

/** Match the whole script before playing any of it. Japanese pauses can differ
 * from the display sentence, so several breaths can share one caption. */
export function speechCues(sentences: readonly string[], script?: readonly DialogueLine[]): SpeechCue[] {
  const matches = script?.length === sentences.length &&
    script.every((line, i) => line.display === sentences[i]);
  return sentences.flatMap((caption, i) => {
    const japanese = matches ? script[i]?.japanese : undefined;
    const parts = japanese ? cutSentences(plainText(japanese), 0, true).sentences : [];
    return (parts.length ? parts : [caption]).map(speech => ({ caption, speech }));
  });
}
