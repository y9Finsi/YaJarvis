import test from "node:test";
import assert from "node:assert/strict";
import {
  aiSectionTabs,
  backLabelForOrigin,
  extensionSectionTabs,
  hrefFor,
  hrefForPanelView,
  isTabRoot,
  isQuasarSettingsOverlayUrl,
  orbStatusMeta,
  resolveBackTarget,
  resolveQuasarRoute,
} from "./navigation.js";

const url = (href) => new URL(href, "http://localhost");

test("route table maps every core Quasar route to the expected tab, section and fallback back target", () => {
  const cases = [
    ["/", "home", "overview", true, false, "/"],
    ["/?section=diagnostics", "home", "diagnostics", true, false, "/"],
    ["/player", "home", "player", false, true, "/"],
    ["/home-assistant#scenarios", "ext", "scenarios", false, true, "/plugins?section=scenarios"],
    ["/home-assistant?scenario=morning#scenarios", "ext", "scenarios", false, true, "/plugins?section=scenarios"],
    ["/plugins", "ext", "installed", true, false, "/plugins"],
    ["/plugins?section=catalog", "ext", "catalog", true, false, "/plugins?section=catalog"],
    ["/plugins?section=updates", "ext", "updates", true, false, "/plugins?section=updates"],
    ["/plugins/weather-ru", "ext", "installed", false, true, "/plugins"],
    ["/speaker", "settings", "general", true, false, "/speaker"],
    ["/speaker?section=ambient", "settings", "ambient", true, false, "/speaker?section=ambient"],
    ["/speaker#audio", "settings", "device", false, true, "/speaker?section=device"],
    ["/speaker#alice", "settings", "device", false, true, "/speaker?section=device"],
    ["/speaker#sounds", "settings", "device", false, true, "/speaker?section=device"],
    ["/speaker#bluetooth", "settings", "network", false, true, "/speaker?section=network"],
    ["/speaker#house", "settings", "network", false, true, "/speaker?section=network"],
    ["/speaker#system", "settings", "system", false, true, "/speaker?section=system"],
    ["/training", "settings", "device", false, true, "/speaker?section=device"],
    ["/security#updates", "settings", "system", false, true, "/speaker?section=system"],
    ["/security#backup", "settings", "system", false, true, "/speaker?section=system"],
    ["/memory", "ai", "memory", false, true, "/profiles/p1"],
    ["/characters", "ai", "characters", false, true, "/profiles/p1"],
    ["/connections", "ai", "providers", false, true, "/profiles/p1"],
    ["/profiles/p1", "ai", "profiles", true, false, "/profiles/p1"],
  ];

  for (const [href, tab, section, isLanding, showBackBar, fallbackHref] of cases) {
    const info = resolveQuasarRoute(url(href), "p1");
    assert.equal(info.tab, tab, `${href} tab`);
    assert.equal(info.section, section, `${href} section`);
    assert.equal(info.isLanding, isLanding, `${href} isLanding`);
    assert.equal(info.showBackBar, showBackBar, `${href} showBackBar`);
    assert.equal(info.fallbackBack.href, fallbackHref, `${href} fallbackBack.href`);
  }
});

test("speaker landing routes resolve to their Stock settings, without changing direct links or pins", () => {
  for (const [section, hash] of [
    ["general", "system"], ["device", "audio"], ["network", "bluetooth"],
    ["system", "system"], ["ambient", "modes"],
  ]) {
    const href = "/speaker?section=" + section;
    assert.equal(hrefForPanelView(url(href), "stock"), "/speaker#" + hash, href);
    assert.equal(hrefForPanelView(url(href), "quasar"), href, href);
  }
  assert.equal(hrefForPanelView(url("/speaker"), "stock"), "/speaker");
  assert.equal(hrefForPanelView(url("/speaker?section=foo"), "stock"), "/speaker?section=foo");
  assert.equal(hrefForPanelView(url("/speaker?section=ambient&ref=fixture"), "stock"), "/speaker?ref=fixture#modes");
  assert.equal(hrefForPanelView(url("/speaker?section=device#sounds"), "stock"), "/speaker?section=device#sounds");
  assert.equal(hrefForPanelView(url("/speaker?section=ambient&pin=1"), "stock"), "/speaker?section=ambient&pin=1");
  assert.equal(hrefForPanelView(url("/plugins?section=catalog"), "stock"), "/plugins?section=catalog");
});

test("explicit panel switches land on the appropriate appearance page and discard stale view overrides", () => {
  assert.equal(hrefForPanelView(url("/speaker?view=quasar"), "stock", true), "/speaker#system");
  assert.equal(hrefForPanelView(url("/speaker?section=ambient&view=quasar"), "stock", true), "/speaker#modes");
  assert.equal(hrefForPanelView(url("/speaker?view=stock#system"), "quasar", true), "/speaker");
  assert.equal(hrefForPanelView(url("/speaker?view=quasar#system"), "quasar"), "/speaker?view=quasar#system");
  assert.equal(hrefForPanelView(url("/speaker?view=stock#light"), "quasar", true), "/speaker#light");
  assert.equal(hrefForPanelView(url("/speaker?pin=1&view=stock#system"), "quasar", true), "/speaker?pin=1#system");
  assert.equal(hrefForPanelView(url("/speaker?pin&view=stock#system"), "quasar", true), "/speaker?pin#system");
  assert.equal(hrefForPanelView(url("/speaker?section=device&ref=a%20b&flag"), "stock"), "/speaker?ref=a%20b&flag#audio");
  assert.equal(hrefForPanelView(url("/profiles/p1?view=quasar#voice"), "stock", true), "/profiles/p1#voice");
});

test("desktop overlay preserves Quasar settings and inline pinned destinations", () => {
  for (const href of ["/speaker#audio", "/speaker#alice", "/security#backup", "/charts", "/logs", "/console", "/training"]) {
    assert.equal(isQuasarSettingsOverlayUrl(url(href)), true, href);
  }
  for (const href of ["/speaker", "/speaker?section=device", "/speaker?section=network", "/speaker?section=system",
    "/speaker?section=ambient", "/speaker?pin=1#audio", "/security?pin=1#backup", "/profiles/p1", "/memory"]) {
    assert.equal(isQuasarSettingsOverlayUrl(url(href)), false, href);
  }
});

test("returns preserve exact pathname, query and hash for plugin detail views and respect fallback when absent", () => {
  const returns = new Map();
  const originHref = "/plugins?section=catalog&q=music";
  returns.set("/plugins/ytm-alice", { href: originHref, label: "Каталог", scrollY: 420 });

  const pluginRoute = resolveQuasarRoute(url("/plugins/ytm-alice"), "p1");
  assert.deepEqual(resolveBackTarget(returns, "/plugins/ytm-alice", pluginRoute), {
    href: originHref,
    label: "Каталог",
    scrollY: 420,
  });

  // Direct link with no saved return falls back to the Installed section.
  assert.deepEqual(resolveBackTarget(returns, "/plugins/other", resolveQuasarRoute(url("/plugins/other"), "p1")), {
    href: "/plugins",
    label: "Установленные",
    scrollY: 0,
  });

  // Self-referencing saved entry is ignored.
  returns.set("/plugins/loop", { href: "/plugins/loop", label: "Loop", scrollY: 10 });
  assert.equal(resolveBackTarget(returns, "/plugins/loop", resolveQuasarRoute(url("/plugins/loop"), "p1")).href, "/plugins");
});

test("tab root detection requires empty search and hash so deep links keep return history", () => {
  const tabs = [
    { id: "home", href: "/" },
    { id: "ai", href: "/profiles/p1" },
    { id: "ext", href: "/plugins" },
    { id: "settings", href: "/speaker" },
  ];
  assert.equal(isTabRoot(url("/speaker"), tabs), true);
  assert.equal(isTabRoot(url("/speaker?section=ambient"), tabs), false);
  assert.equal(isTabRoot(url("/speaker#bluetooth"), tabs), false);
  assert.equal(isTabRoot(url("/plugins?section=updates"), tabs), false);
  assert.equal(hrefFor(url("/home-assistant?scenario=1#scenarios")), "/home-assistant?scenario=1#scenarios");

  const fromUpdates = url("/plugins?section=updates");
  assert.equal(backLabelForOrigin(fromUpdates, resolveQuasarRoute(fromUpdates, "p1"), [["Плагины", "Каталог", "/plugins"]]), "Обновления");
  const fromAudio = url("/speaker#audio");
  assert.equal(backLabelForOrigin(fromAudio, resolveQuasarRoute(fromAudio, "p1"), [["Колонка", "Звук", "/speaker#audio"]]), "Звук");
});

test("extension tabs attach updates badge only when count > 0 and AI tabs link to all four subsections", () => {
  const withoutBadge = extensionSectionTabs(0);
  assert.equal(withoutBadge.find((t) => t.id === "updates")?.badge, undefined);

  const withBadge = extensionSectionTabs(3);
  assert.equal(withBadge.find((t) => t.id === "updates")?.badge, 3);
  assert.equal(withBadge.find((t) => t.id === "installed")?.badge, undefined);

  assert.deepEqual(
    aiSectionTabs("main").map((t) => [t.id, t.href]),
    [
      ["profiles", "/profiles/main"],
      ["providers", "/connections"],
      ["characters", "/characters"],
      ["memory", "/memory"],
    ],
  );
});

test("orbStatusMeta distinguishes mute, missing mic, wake disabled, missing wake model and legacy mute", () => {
  assert.equal(orbStatusMeta({ state: "mute", micState: "muted" }).text, "Микрофон выкл.");
  assert.equal(orbStatusMeta({ state: "off", micState: "no_mic" }).text, "Нет микрофона");
  assert.equal(orbStatusMeta({ state: "mute", micState: "wake_disabled" }).text, "Активация выкл.");
  assert.equal(orbStatusMeta({ state: "mute", micState: "no_wake_model" }).text, "Нет модели слова");
  assert.equal(orbStatusMeta({ state: "mute", micState: "no_wake_word" }).text, "Только по кнопке");
  assert.equal(orbStatusMeta({ state: "listening", micState: "talking" }).text, "Слушает");
  assert.equal(orbStatusMeta({ state: "idle", micState: "ready" }).text, "На связи");
  // Legacy orb payload without micState must not claim microphone is physically muted.
  assert.equal(orbStatusMeta({ state: "mute", text: "old" }).text, "Активация недоступна");
});
