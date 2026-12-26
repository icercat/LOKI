// Process 20 ms at a time. Keep level and periodicity only.
export class ReactionGate {
  private baseline: number[] = [];
  private votes: number[] = [];
  private armed = true;
  private quiet = 0;
  private until = 0;
  take(samples: Float32Array, now: number, threshold = -20) {
    if (now < this.until || samples.length !== 320) return false;
    const mean = samples.reduce((sum, x) => sum + x, 0) / samples.length;
    const energy = samples.reduce((sum, x) => sum + (x - mean) ** 2, 0);
    const db = 10 * Math.log10(Math.max(1e-10, energy / samples.length));
    const floor = this.baseline.slice().sort((a, b) => a-b)[Math.floor(this.baseline.length * .8)] ?? -90;
    const gate = Math.max(threshold, Math.min(-5, floor+10));
    if (this.baseline.length < 75 || db < gate) {
      this.baseline.push(db);
      if (this.baseline.length > 250) this.baseline.shift();
      if (this.baseline.length < 75) return false;
    }
    this.quiet = db < gate-4 ? this.quiet+1 : 0;
    if (this.quiet >= 20) this.armed = true;
    if (!this.armed) return false;
    let vote = 0;
    if (db >= gate) {
      vote = 1;
      for (let lag = 25; lag < 188; lag++) {
        let sum = 0;
        for (let i = lag; i < samples.length; i++) sum += (samples[i]!-mean)*(samples[i-lag]!-mean);
        if (sum > .24 * energy) { vote = 2; break; }
      }
    }
    this.votes.push(vote);
    if (this.votes.length > 7) this.votes.shift();
    if (this.votes.filter(Boolean).length < 5 || this.votes.filter((v) => v === 2).length < 3) return false;
    this.armed = false;
    this.until = now + 3;
    this.votes = [];
    return true;
  }
}
