// Named sections are URL-addressable. Unrecognized or missing names return the
// existing landing view, preserving old links and browser history.
export const HOME_SECTIONS = [
  ["overview", "Обзор"], ["chat", "Диалог"], ["player", "Плеер"],
  ["schedule", "Расписание"], ["diagnostics", "Диагностика"],
];
export const EXTENSION_SECTIONS = [
  ["installed", "Установленные"], ["catalog", "Каталог"], ["updates", "Обновления"],
  ["scenarios", "Сценарии"], ["tasks", "Задачи"],
];
export const AI_SECTIONS = [
  ["profiles", "Ассистенты"], ["providers", "Провайдеры"],
  ["characters", "Характеры"], ["memory", "Память"],
];
export const SETTINGS_SECTIONS = [
  ["general", "Общие"], ["device", "Устройство и звук"], ["network", "Сеть"],
  ["system", "Система"], ["ambient", "Фон"],
];

export function selectedSection(url, sections) {
  const section = url.searchParams.get("section");
  return sections.some(([id]) => id === section) ? section : sections[0][0];
}

export function sectionHref(path, section, sections) {
  return section === sections[0][0] ? path : path + "?section=" + encodeURIComponent(section);
}

const sectionIcons = {
  general: "tune", device: "speaker", network: "wifi", system: "shield", ambient: "moon",
  installed: "puzzle", catalog: "grid", updates: "bolt", scenarios: "home", tasks: "list",
  profiles: "mic", providers: "radio", characters: "heart", memory: "read",
};
export function sectionTabs(path, sections) {
  return sections.map(([id, label]) => ({ id, label, href: sectionHref(path, id, sections), glyph: sectionIcons[id] }));
}

export function homeSection(url) {
  const section = selectedSection(url, HOME_SECTIONS);
  if (["#alarms", "#timers", "#reminders"].includes(url.hash) && section !== "overview") return "schedule";
  return section;
}

const homeWidgets = {
  chat: ["chat", "events"], player: ["player"], schedule: ["schedule"],
  diagnostics: ["metrics", "logs", "updates"],
};
export function widgetsForSection(section, widgets) {
  if (section === "overview") return widgets;
  return widgets.filter((id) => homeWidgets[section]?.includes(id));
}

export function catalogFilter(section, catalogPreference) {
  if (section === "updates") return "updates";
  if (section === "catalog") return catalogPreference === "all" ? "all" : "available";
  return "installed";
}
