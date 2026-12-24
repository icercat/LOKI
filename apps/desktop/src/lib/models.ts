/** Such a model turns text into numbers and cannot chat. */
export const isEmbedding = (name: string): boolean => /embed|bge|minilm|\bgte\b|\be5\b/i.test(name);

/** Good at Chinese; the built-in memory uses the same one. */
export const EMBEDDING = "snowflake-arctic-embed2";
