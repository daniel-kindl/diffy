// One update job at a time: a check or an install. An answer or a progress of a job that
// is over changes nothing.
import {
  CHECKING,
  DOWNLOADING,
  installFailedText,
  progressView,
  readCheck,
  updateView,
  type UpdateView,
} from "./updates";

interface Backend {
  show: (view: UpdateView) => void;
  check: (manual: boolean) => Promise<unknown>;
  /** The progress of the install has this number (`attempt`). */
  install: (attempt: number) => Promise<unknown>;
  /** A check is often faster than the eye, so the spinner of a manual one stays this long. */
  shown: () => Promise<unknown>;
}

export class UpdateRun {
  /** The target of an update that did not install at the last start (Q77). */
  notInstalled: string | undefined;
  private job: "check" | "install" | undefined;
  /** The person started a job. */
  private used = false;
  private attempt = 0;
  private atStart: Promise<unknown> | undefined;

  constructor(private readonly backend: Backend) {}

  /** The check at start. It says nothing while it runs. */
  async checkAtStart(): Promise<void> {
    // The person was faster, and that answer stays.
    if (this.used) return;
    this.atStart = this.ask(false);
    const answer = await this.atStart;
    this.atStart = undefined;
    // The person started a check in the meantime: that one shows the answer.
    if (this.used) return;
    this.backend.show(updateView(readCheck(answer), false, this.notInstalled));
  }

  async check(): Promise<void> {
    if (this.job) return;
    this.job = "check";
    this.used = true;
    this.backend.show(CHECKING);
    const [answer] = await Promise.all([this.answer(), this.backend.shown()]);
    this.job = undefined;
    this.backend.show(updateView(readCheck(answer), true, this.notInstalled));
    this.notInstalled = undefined;
  }

  async install(): Promise<void> {
    if (this.job) return;
    this.job = "install";
    this.used = true;
    this.attempt++;
    this.backend.show(DOWNLOADING);
    try {
      // An install that works ends with a restart, so only a failure ends the wait here.
      await this.backend.install(this.attempt);
    } catch (e) {
      this.job = undefined;
      this.backend.show({ text: installFailedText(String(e)), canInstall: false });
    }
  }

  progress(payload: unknown): void {
    if (this.job !== "install") return;
    const view = progressView(payload, this.attempt);
    if (view) this.backend.show(view);
  }

  /** Two checks never run together: Rust keeps the update that the last one found, and it
   * must be the one that the page shows. */
  private async answer(): Promise<unknown> {
    const earlier = await this.atStart;
    const { state } = readCheck(earlier);
    // A check at start can be off or fail, and then the person gets a new one.
    return state === "current" || state === "available" ? earlier : this.ask(true);
  }

  private ask(manual: boolean): Promise<unknown> {
    return this.backend
      .check(manual)
      .catch((e: unknown) => ({ state: "failed", message: String(e) }));
  }
}
