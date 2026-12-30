import { spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { performance } from "node:perf_hooks";

const runs = 7;
const steps = 4096;

function invoke(exe, mode) {
  const start = performance.now();
  const result = spawnSync(exe, [mode], { windowsHide: true });
  const ms = performance.now() - start;
  if (result.error) throw result.error;
  if (result.status !== 0 || result.stderr.length) {
    const detail = result.stderr.toString().slice(0, 500);
    throw new Error(`${exe} ${mode} exited with ${result.signal ?? result.status} ${detail}`);
  }
  // Only normalize CRLF. Empty choices, including step zero, are significant.
  return { ms, output: result.stdout.toString().replaceAll("\r\n", "\n") };
}

function trace(exe) {
  const lines = invoke(exe, "trace").output.split("\n");
  if (lines.pop() !== "" || lines.length !== steps) {
    throw new Error(`${exe} must print ${steps} LF-terminated choices`);
  }
  return lines;
}

function medians(exes, mode, expected) {
  const samples = [[], []];
  for (let round = 0; round < runs; round++) {
    // Reverse the order of each successive pair to alternate who runs first.
    for (const index of round % 2 ? [1, 0] : [0, 1]) {
      const { ms, output } = invoke(exes[index], mode);
      if (output !== expected) {
        throw new Error(`${exes[index]} ${mode} produced unexpected output in round ${round + 1}`);
      }
      samples[index].push(ms);
    }
  }
  return samples.map((times) => times.sort((a, b) => a - b)[Math.floor(runs / 2)]);
}

function report(label, [rust, blood]) {
  console.log(
    `${label}   Rust ${rust.toFixed(3)} ms   Blood ${blood.toFixed(3)} ms   Blood/Rust ${(blood / rust).toFixed(3)}x`,
  );
}

function main() {
  if (process.argv.length !== 4) {
    throw new Error("Usage: node blood/verify/compare.mjs <reference exe> <Blood exe>");
  }
  const exes = process.argv.slice(2).map((path) => resolve(path));
  const [rust, blood] = exes.map(trace);
  for (let i = 0; i < steps; i++) {
    if (!/^[1-4]{0,4}$/.test(rust[i]) || rust[i] !== blood[i]) {
      throw new Error(`Trace mismatch at step ${i}   Rust "${rust[i]}"   Blood "${blood[i]}"`);
    }
  }

  const [checksum, actual] = exes.map((exe) => invoke(exe, "bench").output);
  if (!/^\d+\n$/.test(checksum) || checksum !== actual) {
    throw new Error(`Checksum mismatch   Rust ${JSON.stringify(checksum)}   Blood ${JSON.stringify(actual)}`);
  }

  const bench = medians(exes, "bench", checksum);
  const empty = medians(exes, "empty", "");
  console.log(`Matched ${steps} choices and 1,000,000-step checksum ${checksum.slice(0, -1)}`);
  console.log(`Process medians over ${runs} runs each, including startup`);
  report("bench", bench);
  report("empty", empty);
}

try {
  main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
