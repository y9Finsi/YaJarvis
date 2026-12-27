export const HOME_LAYOUT_KEY = "yajarvis.quasar.home-layout";
export const HOME_WIDGETS = Object.freeze({
  chat: "Общение",
  player: "Плеер",
  schedule: "Расписание",
  stats: "Состояние колонки",
  events: "События",
  updates: "Обновления",
  metrics: "Диагностика",
  logs: "Логи",
});
const widgetIds = Object.keys(HOME_WIDGETS);
const fullWidth = ["chat", "stats", "events", "updates", "metrics"];
const defaultHidden = ["metrics", "logs"];

function isRecord(value) {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function widgetList(value, fallback) {
  return Array.isArray(value) ? [...new Set(value.filter((id) => widgetIds.includes(id)))] : [...fallback];
}

export function normalizeHomeLayout(value) {
  const saved = isRecord(value);
  const order = widgetList(saved ? value.order : null, []);
  return {
    columns: saved && value.columns === 1 ? 1 : 2,
    order: [...order, ...widgetIds.filter((id) => !order.includes(id))],
    full: widgetList(saved ? value.full : null, fullWidth),
    hidden: widgetList(saved ? value.hidden : null, saved ? [] : defaultHidden),
  };
}

export function readHomeLayout(storage) {
  try { return normalizeHomeLayout(JSON.parse(storage?.getItem(HOME_LAYOUT_KEY))); }
  catch { return normalizeHomeLayout(); }
}

export function writeHomeLayout(layout, storage) {
  storage.setItem(HOME_LAYOUT_KEY, JSON.stringify(normalizeHomeLayout(layout)));
}

export function moveHomeWidget(layout, id, neighbor) {
  const order = [...layout.order];
  const a = order.indexOf(id), b = order.indexOf(neighbor);
  if (a < 0 || b < 0) return layout;
  [order[a], order[b]] = [order[b], order[a]];
  return { ...layout, order };
}

// Stretch the trailing narrow widget in any odd run before a full widget or the
// end of the grid so two-column layouts never leave an empty half-row.
// Saved layout.full and layout.order are never mutated.
export function computeRenderedFull(layout, visibleIds) {
  const fullSet = new Set(layout.columns === 2 ? layout.full : visibleIds);
  if (layout.columns !== 2) return fullSet;
  if (visibleIds.length === 1) return new Set(visibleIds);
  const result = new Set();
  let run = [];
  const flush = () => {
    if (run.length % 2 === 1) result.add(run[run.length - 1]);
    run = [];
  };
  for (const id of visibleIds) {
    if (fullSet.has(id)) {
      flush();
      result.add(id);
    } else {
      run.push(id);
    }
  }
  flush();
  return result;
}
