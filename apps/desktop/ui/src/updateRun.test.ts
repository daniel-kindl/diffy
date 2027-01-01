import { describe, expect, it, vi } from "vitest";
import { UpdateRun } from "./updateRun";
import type { UpdateView } from "./updates";

function deferred() {
  let resolve: (value: unknown) => void = () => {};
  let reject: (reason: unknown) => void = () => {};
  const promise = new Promise<unknown>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

function setUp() {
  const views: UpdateView[] = [];
  const checks: (ReturnType<typeof deferred> & { manual: boolean })[] = [];
  const installs: (ReturnType<typeof deferred> & { attempt: number })[] = [];
  const shown = vi.fn(() => Promise.resolve());
  const run = new UpdateRun({
    show: (view) => views.push(view),
    check: (manual) => {
      const answer = { ...deferred(), manual };
      checks.push(answer);
      return answer.promise;
    },
    install: (attempt) => {
      const answer = { ...deferred(), attempt };
      installs.push(answer);
      return answer.promise;
    },
    shown,
  });
  return { run, checks, installs, shown, last: () => views.at(-1), views };
}
const AVAILABLE = { state: "available", version: "1.3.0" };
const settle = () => new Promise((done) => setTimeout(done));

describe("one update job at a time", () => {
  it("shares the check at start with a manual one", async () => {
    const { run, checks, last, views } = setUp();
    const start = run.checkAtStart();
    const manual = run.check();
    await settle();
    expect(checks).toHaveLength(1);
    expect(last()?.busy).toEqual({ kind: "wait" });
    checks[0]?.resolve(AVAILABLE);
    await Promise.all([start, manual]);
    expect(checks).toHaveLength(1);
    expect(last()).toEqual({ text: "Diffy 1.3.0 is available.", canInstall: true });
    expect(views).toHaveLength(2);
  });

  it.each([{ state: "disabled", reason: "off" }, { state: "failed", message: "offline" }, null])(
    "asks again when the check at start gave no answer: %j",
    async (answer) => {
      const { run, checks, last } = setUp();
      const start = run.checkAtStart();
      const manual = run.check();
      checks[0]?.resolve(answer);
      await settle();
      expect(checks.map((c) => c.manual)).toEqual([false, true]);
      expect(last()?.busy).toEqual({ kind: "wait" });
      checks[1]?.resolve({ state: "current" });
      await Promise.all([start, manual]);
      expect(last()).toEqual({ text: "Diffy is up to date.", canInstall: false });
    },
  );

  it("does not check at start when the person was faster", async () => {
    const { run, checks, last } = setUp();
    const manual = run.check();
    await settle();
    await run.checkAtStart();
    checks[0]?.resolve(AVAILABLE);
    await manual;
    await run.checkAtStart();
    expect(checks.map((c) => c.manual)).toEqual([true]);
    expect(last()?.canInstall).toBe(true);
  });

  it("does not repeat the answer of an earlier check at start", async () => {
    const { run, checks } = setUp();
    const start = run.checkAtStart();
    checks[0]?.resolve({ state: "current" });
    await start;
    void run.check();
    await settle();
    expect(checks.map((c) => c.manual)).toEqual([false, true]);
  });

  it("starts no second check and no install during a check", async () => {
    const { run, checks, installs } = setUp();
    void run.check();
    void run.check();
    void run.install();
    await settle();
    expect([checks.length, installs.length]).toEqual([1, 0]);
  });

  it("ends the wait when the check fails", async () => {
    const { run, checks, last } = setUp();
    const manual = run.check();
    await settle();
    checks[0]?.reject("offline");
    await manual;
    expect(last()).toEqual({ text: "The update check failed: offline", canInstall: false });
  });

  it("shows the progress of the running install only", async () => {
    const { run, installs, last } = setUp();
    const first = run.install();
    run.progress({ attempt: 1, phase: "downloading", percent: 10 });
    expect(last()?.busy).toEqual({ kind: "download", percent: 10 });
    installs[0]?.reject("The update did not install: no space");
    await first;
    const failed = last();
    expect(failed?.busy).toBeUndefined();
    // A late event, with nothing running, during a check and during the next install.
    const late = { attempt: 1, phase: "downloading", percent: 11 };
    run.progress(late);
    expect(last()).toBe(failed);
    void run.install();
    expect(installs.map((i) => i.attempt)).toEqual([1, 2]);
    run.progress(late);
    expect(last()?.busy).toEqual({ kind: "download", percent: null });
  });

  it("keeps the spinner of a check when a late progress comes", async () => {
    const { run, installs, last } = setUp();
    const first = run.install();
    installs[0]?.reject("failed");
    await first;
    void run.check();
    run.progress({ attempt: 1, phase: "installing" });
    expect(last()?.text).toBe("Checking for updates");
  });
});
