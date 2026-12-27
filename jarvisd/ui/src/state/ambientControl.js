import { derived, get, writable } from "svelte/store";
import { ambientStateLabel, hasAmbientCapability, isAmbientActive, stopAmbient } from "#components/QuasarView/ambientApi.js";
import { toast } from "#helpers/core.js";
import { reload, speaker } from "./panelState.js";

export const ambientStopPending = writable(false);
export const ambientControl = derived([speaker, ambientStopPending], ([state, pending]) => {
  if (!pending && !isAmbientActive(state)) return null;
  const ambient = state?.ambient;
  const available = hasAmbientCapability(state);
  return { label: ambientStateLabel(ambient, available), paused: !available || ambient?.state === "paused", pending };
});

// The panel can change theme while the request is in flight. All stop buttons
// share this guard and wait for confirmation from the same authoritative state.
export async function stopAmbientFromPanel() {
  const state = get(speaker);
  if (!isAmbientActive(state) || get(ambientStopPending)) return;
  ambientStopPending.set(true);
  try {
    await stopAmbient(state);
    await reload();
    if (isAmbientActive(get(speaker))) toast("Ядро не подтвердило остановку фона", true);
    else toast("Фоновый режим остановлен");
  } catch (error) {
    toast(error.message, true);
  } finally {
    ambientStopPending.set(false);
  }
}
