/**
 * The phone's choice of microphone for the Room Track. No imports beyond types, so `node --test` runs it as it is
 * (tests/ui).
 */
import type { InputDevice } from "./api";

export interface MicChoice {
  /** Saved as `phoneMic`; "" is the phone's own microphones. */
  value: string;
  label: string;
}

/**
 * What Settings offers: the phone's microphones first, as the default, then each connected headset mic. A saved
 * mic that is unplugged stays selectable, named from its key (`kind:name`).
 */
export function phoneMicChoices(devices: InputDevice[], saved: string | null): MicChoice[] {
  const choices = [{ value: "", label: "Phone's microphones" }, ...devices.map((d) => ({ value: d.key, label: d.name }))];
  if (saved && !devices.some((d) => d.key === saved)) {
    const name = saved.slice(saved.indexOf(":") + 1) || saved;
    choices.push({ value: saved, label: `${name} (not connected)` });
  }
  return choices;
}
