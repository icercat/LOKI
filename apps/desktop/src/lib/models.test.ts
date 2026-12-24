import { expect, it } from "vitest";
import { EMBEDDING, isEmbedding } from "./models";

it("tells models that find memories from models that chat", () => {
  const found = [EMBEDDING, "bge-m3:latest", "all-minilm", "multilingual-e5-large", "qwen3-embedding:0.6b"];
  expect(found.filter(isEmbedding)).toEqual(found);
  expect(["qwen3.8:27b", "gemma4:e2b", "llama3.5"].filter(isEmbedding)).toEqual([]);
});
