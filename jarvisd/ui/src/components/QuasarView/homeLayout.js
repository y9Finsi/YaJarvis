export const HOME_LAYOUT_KEY = "yajarvis.quasar.home-layout";
export const HOME_WIDGETS = Object.freeze({
  stats: "Состояние колонки",
  chat: "Общение",
  events: "События",
  player: "Плеер",
  schedule: "Расписание",
  metrics: "Диагностика",
  logs: "Логи",
  updates: "Обновления",
});
const widgetIds = Object.keys(HOME_WIDGETS);
const fullWidth = ["stats", "chat", "events", "updates"];

function widgetList(value, fallback) {
  return Array.isArray(value) ? [...new Set(value.filter((id) => widgetIds.includes(id)))] : [...fallback];
}

export function normalizeHomeLayout(value) {
  const order = widgetList(value?.order, []);
  return {
    columns: value?.columns === 1 ? 1 : 2,
    order: [...order, ...widgetIds.filter((id) => !order.includes(id))],
    full: widgetList(value?.full, fullWidth),
    hidden: widgetList(value?.hidden, value && typeof value === "object" ? [] : ["metrics", "logs"]),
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
