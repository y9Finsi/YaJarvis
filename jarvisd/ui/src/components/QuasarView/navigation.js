import {
  AI_SECTIONS,
  EXTENSION_SECTIONS,
  HOME_SECTIONS,
  SETTINGS_SECTIONS,
  homeSection,
  sectionHref,
  sectionTabs,
  selectedSection,
} from "./subcategories.js";
import { profilePath } from "#helpers/paths.js";

const SECTION_LABELS = new Map([
  ...HOME_SECTIONS,
  ...AI_SECTIONS,
  ...EXTENSION_SECTIONS,
  ...SETTINGS_SECTIONS,
]);

export function hrefFor(url) {
  return url.pathname + url.search + url.hash;
}

const STOCK_SPEAKER_SECTIONS = new Map([
  ["general", "#system"], // Appearance controls live in native System settings.
  ["device", "#audio"],
  ["network", "#bluetooth"],
  ["system", "#system"],
  ["ambient", "#modes"], // Native Modes is where local background events are configured.
]);

function omitRawSearchParam(url, name) {
  if (!url.searchParams.has(name)) return;
  // URLSearchParams.delete reserializes unrelated query values and turns bare
  // flags such as ?pin into ?pin=. Preserve the original remaining components.
  url.search = url.search.slice(1).split("&")
    .filter((pair) => !new URLSearchParams(pair).has(name)).join("&");
}

// Quasar's landing pages use ?section=. Stock renders native setting hashes.
// Keep direct native deep links, pin identity and unrelated query parameters.
export function hrefForPanelView(url, mode, switching = false) {
  const next = new URL(url.href);
  if (switching) omitRawSearchParam(next, "view"); // don't reapply a stale override on reload
  if (next.pathname !== "/speaker" || next.searchParams.has("pin")) return hrefFor(next);

  const section = next.searchParams.get("section");
  if (mode === "stock" && !next.hash) {
    const hash = STOCK_SPEAKER_SECTIONS.get(section ?? (switching ? "general" : ""));
    if (hash) {
      omitRawSearchParam(next, "section");
      next.hash = hash;
    }
  } else if (mode === "quasar" && switching && next.hash === "#system" && !section) {
    // The Stock view picker lives at #system; its Quasar equivalent is General.
    next.hash = "";
  }
  return hrefFor(next);
}

export function sectionLabel(id, fallback = "") {
  return SECTION_LABELS.get(id) || fallback;
}

export function aiSectionTabs(activeProfileId = "new") {
  const hrefs = {
    profiles: profilePath(activeProfileId),
    providers: "/connections",
    characters: "/characters",
    memory: "/memory",
  };
  return sectionTabs("", AI_SECTIONS).map((tab) => ({
    ...tab,
    href: hrefs[tab.id] || tab.href,
  }));
}

export function extensionSectionTabs(updatesCount = 0) {
  const count = Number(updatesCount) || 0;
  return sectionTabs("/plugins", EXTENSION_SECTIONS).map((tab) =>
    tab.id === "updates" && count > 0 ? { ...tab, badge: count } : tab
  );
}

function settingsSectionForSpeakerHash(hash) {
  if (hash === "#bluetooth" || hash === "#house") return "network";
  if (hash === "#system") return "system";
  if (hash === "#ambient") return "ambient";
  return "device";
}

// Shared by rendering and return navigation. Query sections on /speaker
// belong to Quasar; only native speaker subsections open in a desktop overlay.
export function isQuasarSettingsOverlayUrl(url) {
  if (!url || url.searchParams.has("pin")) return false;
  if (url.pathname === "/speaker") return Boolean(url.hash);
  return ["/security", "/charts", "/logs", "/console", "/training"].includes(url.pathname);
}

export function resolveQuasarRoute(url, activeProfileId = "new") {
  const path = url.pathname || "/";
  const hash = url.hash || "";

  if (path === "/") {
    const section = homeSection(url);
    return {
      tab: "home",
      section,
      sectionLabel: sectionLabel(section, "Главная"),
      isLanding: true,
      isAiRoute: false,
      showBackBar: false,
      fallbackBack: { href: "/", label: "Главная" },
    };
  }

  if (path === "/player" || path.startsWith("/player/")) {
    return {
      tab: "home",
      section: "player",
      sectionLabel: sectionLabel("player", "Плеер"),
      isLanding: false,
      isAiRoute: false,
      showBackBar: true,
      fallbackBack: { href: "/", label: "Главная" },
    };
  }

  if (path === "/profiles" || path.startsWith("/profiles/")) {
    return {
      tab: "ai",
      section: "profiles",
      sectionLabel: sectionLabel("profiles", "Ассистенты"),
      isLanding: true,
      isAiRoute: true,
      showBackBar: false,
      fallbackBack: { href: profilePath(activeProfileId), label: "Ассистенты" },
    };
  }

  if (path === "/connections" || path.startsWith("/connections/")) {
    return {
      tab: "ai",
      section: "providers",
      sectionLabel: sectionLabel("providers", "Провайдеры"),
      isLanding: false,
      isAiRoute: true,
      showBackBar: true,
      fallbackBack: { href: profilePath(activeProfileId), label: "Настройка ИИ" },
    };
  }

  if (path === "/characters" || path.startsWith("/characters/")) {
    return {
      tab: "ai",
      section: "characters",
      sectionLabel: sectionLabel("characters", "Характеры"),
      isLanding: false,
      isAiRoute: true,
      showBackBar: true,
      fallbackBack: { href: profilePath(activeProfileId), label: "Настройка ИИ" },
    };
  }

  if (path === "/memory" || path.startsWith("/memory/")) {
    return {
      tab: "ai",
      section: "memory",
      sectionLabel: sectionLabel("memory", "Память"),
      isLanding: false,
      isAiRoute: true,
      showBackBar: true,
      fallbackBack: { href: profilePath(activeProfileId), label: "Настройка ИИ" },
    };
  }

  if (path === "/plugins") {
    const section = selectedSection(url, EXTENSION_SECTIONS);
    return {
      tab: "ext",
      section,
      sectionLabel: sectionLabel(section, "Расширения"),
      isLanding: true,
      isAiRoute: false,
      showBackBar: false,
      fallbackBack: { href: sectionHref("/plugins", section, EXTENSION_SECTIONS), label: sectionLabel(section, "Расширения") },
    };
  }

  if (path.startsWith("/plugins/")) {
    return {
      tab: "ext",
      section: "installed",
      sectionLabel: sectionLabel("installed", "Установленные"),
      isLanding: false,
      isAiRoute: false,
      showBackBar: true,
      fallbackBack: { href: sectionHref("/plugins", "installed", EXTENSION_SECTIONS), label: sectionLabel("installed", "Установленные") },
    };
  }

  if (path === "/home-assistant" || path.startsWith("/home-assistant/")) {
    return {
      tab: "ext",
      section: "scenarios",
      sectionLabel: sectionLabel("scenarios", "Сценарии"),
      isLanding: false,
      isAiRoute: false,
      showBackBar: true,
      fallbackBack: { href: sectionHref("/plugins", "scenarios", EXTENSION_SECTIONS), label: sectionLabel("scenarios", "Сценарии") },
    };
  }

  if (path === "/speaker" && !hash) {
    const section = selectedSection(url, SETTINGS_SECTIONS);
    return {
      tab: "settings",
      section,
      sectionLabel: sectionLabel(section, "Настройки"),
      isLanding: true,
      isAiRoute: false,
      showBackBar: false,
      fallbackBack: { href: sectionHref("/speaker", section, SETTINGS_SECTIONS), label: sectionLabel(section, "Настройки") },
    };
  }

  if (path === "/speaker") {
    const section = settingsSectionForSpeakerHash(hash);
    const label = sectionLabel(section, "Настройки");
    return {
      tab: "settings",
      section,
      sectionLabel: label,
      isLanding: false,
      isAiRoute: false,
      showBackBar: true,
      fallbackBack: { href: sectionHref("/speaker", section, SETTINGS_SECTIONS), label },
    };
  }

  if (path === "/training" || path.startsWith("/training/")) {
    const label = sectionLabel("device", "Устройство и звук");
    return {
      tab: "settings",
      section: "device",
      sectionLabel: label,
      isLanding: false,
      isAiRoute: false,
      showBackBar: true,
      fallbackBack: { href: sectionHref("/speaker", "device", SETTINGS_SECTIONS), label },
    };
  }

  const label = sectionLabel("system", "Система");
  return {
    tab: "settings",
    section: "system",
    sectionLabel: label,
    isLanding: false,
    isAiRoute: false,
    showBackBar: true,
    fallbackBack: { href: sectionHref("/speaker", "system", SETTINGS_SECTIONS), label },
  };
}

export function resolveBackTarget(returnsMap, currentHref, routeInfo) {
  const saved = returnsMap?.get?.(currentHref);
  if (saved && saved.href && saved.href !== currentHref) return saved;
  return { ...routeInfo.fallbackBack, scrollY: 0 };
}

export function isTabRoot(url, tabDefs) {
  if (url.search || url.hash) return false;
  return tabDefs.some((tab) => tab.href === url.pathname);
}

export function backLabelForOrigin(fromUrl, fromRoute, destinations = []) {
  const isSectionLanding =
    fromUrl.pathname === "/" ||
    fromUrl.pathname === "/plugins" ||
    (fromUrl.pathname === "/speaker" && !fromUrl.hash);
  if (isSectionLanding) return fromRoute.sectionLabel;
  return destinations.find((entry) => entry[2] === fromUrl.pathname + fromUrl.hash)?.[1]
    || fromRoute.sectionLabel;
}

export function orbStatusMeta(orb) {
  const detail = orb?.detail || orb?.text || "";
  switch (orb?.micState) {
    case "muted":
      return { text: "Микрофон выкл.", cls: "warn", detail: detail || "Микрофон выключен на колонке" };
    case "no_mic":
      return { text: "Нет микрофона", cls: "warn", detail: detail || "Колонка не присылает звук" };
    case "wake_disabled":
      return { text: "Активация выкл.", cls: "ok", detail: detail || "Микрофон включён, активация по слову выключена" };
    case "no_wake_model":
      return { text: "Нет модели слова", cls: "warn", detail: detail || "Микрофон включён, модель слова активации не установлена" };
    case "no_wake_word":
      return { text: "Только по кнопке", cls: "ok", detail: detail || "Микрофон включён, слово активации не выбрано" };
    default:
      break;
  }
  const st = orb?.state || "idle";
  if (st === "off") return { text: "Нет микрофона", cls: "warn", detail: detail || "Нет звука с колонки" };
  if (st === "mute") return { text: "Активация недоступна", cls: "warn", detail: detail || "Голосовая активация недоступна" };
  if (st === "listening") return { text: "Слушает", cls: "live", detail: detail || "Слушает" };
  if (st === "thinking") return { text: "Думает", cls: "live", detail: detail || "Думает" };
  if (st === "speaking") return { text: "Говорит", cls: "live", detail: detail || "Говорит" };
  return { text: "На связи", cls: "ok", detail: detail || "Колонка ждёт фразу активации" };
}
