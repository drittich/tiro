/**
 * What Android's Back gesture does inside Tiro: the innermost thing open (a Meeting, a tab other than Meetings)
 * registers how to leave it, and Back runs the latest. With nothing registered, Back leaves Tiro as usual.
 */
export class BackStack {
  private handlers: (() => void)[] = [];
  private onchange: (active: boolean) => void;

  /** `onchange` hears whether anything is registered, each time that changes. */
  constructor(onchange: (active: boolean) => void = () => {}) {
    this.onchange = onchange;
  }

  /** Registers how to go back; returns how to unregister it. */
  push(handler: () => void): () => void {
    const entry = () => handler();
    this.handlers.push(entry);
    if (this.handlers.length === 1) this.onchange(true);
    return () => {
      const i = this.handlers.lastIndexOf(entry);
      if (i < 0) return;
      this.handlers.splice(i, 1);
      if (this.handlers.length === 0) this.onchange(false);
    };
  }

  /** Runs the latest handler; false when there is none, so Back should leave Tiro. */
  back(): boolean {
    const handler = this.handlers.at(-1);
    handler?.();
    return !!handler;
  }

  get active(): boolean {
    return this.handlers.length > 0;
  }
}
