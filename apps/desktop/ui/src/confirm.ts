// A two-click confirm for a delete. The first press arms one id. A second press
// on the same id, after a short pause, confirms it. A press on another id arms
// that one instead, and a press that comes too fast (a held key or a double
// click) is ignored, so one gesture cannot both arm and confirm.
export const MIN_CONFIRM_DELAY_MS = 300;

export type Press = "arm" | "confirm" | "ignore";

export class Confirm {
  private armed: number | undefined;
  private armedAt = 0;

  press(id: number, now: number): Press {
    if (this.armed === id) {
      if (now - this.armedAt < MIN_CONFIRM_DELAY_MS) return "ignore";
      this.armed = undefined;
      return "confirm";
    }
    this.armed = id;
    this.armedAt = now;
    return "arm";
  }

  disarm(): void {
    this.armed = undefined;
  }

  get armedId(): number | undefined {
    return this.armed;
  }
}
