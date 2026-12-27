import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const uiRoot = resolve(import.meta.dirname, "../..");
const read = (rel) => readFileSync(resolve(uiRoot, rel), "utf8");

const w3Files = [
  "components/QuasarView/QuasarSettings.svelte",
  "components/QuasarView/QuasarExtensions.svelte",
  "components/QuasarView/QuasarPersonaPrivate.svelte",
  "components/QuasarView/QuasarAmbientCard.svelte",
  "components/QuasarView/AmbientStatusLink.svelte",
  "components/QuasarView/QuasarCommitments.svelte",
  "routes/plugins/components/Catalog.svelte",
];

// Extract markup outside <script> and <style> blocks to inspect user-facing copy.
function userMarkup(source) {
  return source
    .replace(/<script[\s\S]*?<\/script>/g, "")
    .replace(/<style[\s\S]*?<\/style>/g, "");
}

test("W3 user-facing copy removes internal capabilities, wave labels and legacy bridge notes", () => {
  const forbidden = [
    /capabilities\.(mac|persona|quiet_hours|ambient|private_mode|commitments)/,
    /поставка\s+[A-ZА-Я]/i,
    /\bW(5|7|9|10)\b/,
    /\bwave\b/i,
    /Go-мост/i,
    /\bSIGHUP\b/,
    /\bYAM\b/,
    /Студия нод/i,
    /Three\.js/i,
    /\bSTL\b/,
  ];
  for (const file of w3Files) {
    const markup = userMarkup(read(file));
    for (const pattern of forbidden) {
      assert.doesNotMatch(markup, pattern, `${file} contains forbidden term ${pattern}`);
    }
  }
});

test("QuasarSettings removes duplicate QuasarStats, reuses QuasarPinned and separates destructive actions", () => {
  const settings = read("components/QuasarView/QuasarSettings.svelte");
  const home = read("components/QuasarView/QuasarHome.svelte");
  assert.doesNotMatch(settings, /QuasarStats/);
  assert.match(home, /<QuasarStats(\s+[^>]*)?\/>/);
  assert.match(settings, /<QuasarPinned\s+mode="manage"\s+training=\{sidebar\?\.training\}\s*\/>/);
  assert.match(settings, /\/\?view=stock/);
  assert.match(settings, /q-danger-panel/);
  assert.match(settings, /\/security#reset/);
  assert.match(settings, /onclick=\{logout\}/);
});

test("QuasarExtensions passes updates badge to QuasarSubnav and Catalog removes duplicate nav links", () => {
  const extensions = read("components/QuasarView/QuasarExtensions.svelte");
  const catalog = read("routes/plugins/components/Catalog.svelte");
  assert.match(extensions, /extensionSectionTabs\(updateCount\)/);
  assert.match(extensions, /<QuasarSubnav \{tabs\}/);
  assert.doesNotMatch(catalog, /href="\/plugins\?section=catalog"/);
  assert.doesNotMatch(catalog, /href="\/plugins\?section=updates"/);
});

test("Quasar review regressions: isolated filters, update links, ambient aggregates and collapsed pins", () => {
  const catalog = read("routes/plugins/components/Catalog.svelte");
  const home = read("components/QuasarView/QuasarHome.svelte");
  const settings = read("components/QuasarView/QuasarSettings.svelte");
  const pinned = read("components/QuasarView/QuasarPinned.svelte");
  assert.match(catalog, /quasarFiltersBySection/);
  assert.match(catalog, /Обновить все \(\$\{updateTotal\}\)/);
  assert.match(home, /href="\/plugins\?section=updates"/);
  assert.doesNotMatch(home, /href="\/plugins"/);
  assert.match(settings, /данные сохранены/);
  assert.match(settings, /Ниже показаны уже накопленные счётчики/);
  assert.match(pinned, /<dialog/);
  assert.match(pinned, /!\\?\$pinnedSections\.some\(\(saved\) => samePinUrl\(saved, entry\[2\]\)\)/);
});

test("Catalog preserves Stock controls, handles partial errors, and exposes mobile filter toggle in Quasar", () => {
  const catalog = read("routes/plugins/components/Catalog.svelte");
  assert.match(catalog, /stockFilters/);
  assert.match(catalog, /\{#if \$uiView !== "quasar"\}[\s\S]*?<section class="sec">[\s\S]*?Управление/);
  assert.match(catalog, /cat-filter-toggle/);
  assert.match(catalog, /cat-filter-reset/);
  assert.match(catalog, /Официальный каталог недоступен/);
  assert.match(catalog, /Каталог сообщества недоступен/);
  assert.match(catalog, /Показаны последние загруженные данные/);
  assert.match(catalog, /Сторонние плагины автор YaJarvis не проверяет/);
  assert.match(catalog, /if \(busy\) return;/);
});

test("Ambient, Persona, Commitments and Mac tasks keep explicit empty/privacy/unsupported states", () => {
  const ambient = read("components/QuasarView/QuasarAmbientCard.svelte");
  const link = read("components/QuasarView/AmbientStatusLink.svelte");
  const persona = read("components/QuasarView/QuasarPersonaPrivate.svelte");
  const commitments = read("components/QuasarView/QuasarCommitments.svelte");
  const extensions = read("components/QuasarView/QuasarExtensions.svelte");

  assert.match(link, /href="\/speaker\?section=ambient"/);
  assert.match(link, /<AmbientStatus variant="quasar" stopLabel="Остановить"\s*\/>/);
  assert.match(ambient, /ambient\?\.error/);
  assert.match(ambient, /explicitPauseReason/);
  assert.match(ambient, /Разрешение можно отозвать даже при недоступном провайдере/);
  assert.match(ambient, /disabled=\{\$ambientStopPending\} onclick=\{handleStop\}/);

  for (const [name, src] of [
    ["QuasarPersonaPrivate", persona],
    ["QuasarCommitments", commitments],
    ["QuasarExtensions", extensions],
  ]) {
    assert.match(src, /не поддерживается/, `${name} must indicate unsupported state`);
    assert.match(src, /не подключено/, `${name} must indicate disconnected state`);
  }
  assert.match(commitments, /данные скрыты/);
  assert.match(commitments, /нет задач/);
  assert.match(commitments, /ошибка загрузки/);
  assert.match(extensions, /данные скрыты/);
  assert.match(extensions, /нет задач/);
});
