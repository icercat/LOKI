import { afterEach, expect, it } from "vitest";
import { useLoki } from "../state/store";
import { QUIET_MS, resumeQuick } from "./session";

afterEach(() => {
  localStorage.clear();
  useLoki.setState({ openId: null, turns: [] });
});

it("keeps a recent conversation and drops a quiet one", async () => {
  localStorage.setItem("loki.quick", JSON.stringify({ id: "c1", at: 1_000 }));
  useLoki.setState({ openId: "c1" });
  await resumeQuick(1_000 + QUIET_MS - 1);
  expect(useLoki.getState().openId).toBe("c1");
  await resumeQuick(1_000 + QUIET_MS);
  expect(useLoki.getState().openId).toBeNull();
  expect(localStorage.getItem("loki.quick")).toBeNull();
});

it("does not act on a conversation it cannot confirm", async () => {
  localStorage.setItem("loki.quick", JSON.stringify({ id: "gone", at: 1_000 }));
  await resumeQuick(2_000);
  expect(useLoki.getState().openId).toBeNull();
});
