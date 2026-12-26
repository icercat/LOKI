import { ReactionGate } from "./reactionGate";

declare const currentTime: number;
declare function registerProcessor(name: string, processor: typeof ReactionProcessor): void;
declare class AudioWorkletProcessor { readonly port: MessagePort }

class ReactionProcessor extends AudioWorkletProcessor {
  private gate = new ReactionGate();
  private samples = new Float32Array(320);
  private cursor = 0;
  process(inputs: Float32Array[][]) {
    const data = inputs[0]?.[0];
    if (!data) return true;
    for (const x of data) {
      this.samples[this.cursor++] = x;
      if (this.cursor === 320) {
        if (this.gate.take(this.samples, currentTime)) this.port.postMessage(currentTime);
        this.cursor = 0;
      }
    }
    return true;
  }
}
registerProcessor("loki-reaction", ReactionProcessor);
