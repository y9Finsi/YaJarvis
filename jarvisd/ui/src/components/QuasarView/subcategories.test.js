import test from "node:test";
import assert from "node:assert/strict";
import { AI_SECTIONS, EXTENSION_SECTIONS, SETTINGS_SECTIONS, selectedSection, sectionHref, sectionTabs, homeSection, widgetsForSection, catalogFilter } from "./subcategories.js";
const url = (href) => new URL(href, "http://localhost");

test("subcategory links retain legacy landing paths and accept explicit deep links", () => {
  assert.equal(sectionHref("/speaker", "general", SETTINGS_SECTIONS), "/speaker");
  assert.equal(sectionHref("/speaker", "device", SETTINGS_SECTIONS), "/speaker?section=device");
  assert.equal(selectedSection(url("/speaker?section=ambient"), SETTINGS_SECTIONS), "ambient");
  assert.equal(selectedSection(url("/speaker?section=unknown"), SETTINGS_SECTIONS), "general");
  assert.equal(selectedSection(url("/plugins?section=scenarios"), EXTENSION_SECTIONS), "scenarios");
});
test("home overview retains configured order and diagnostics contains native metrics without duplicate summary", () => {
  const widgets = ["logs","stats","chat","player","schedule","events","metrics","updates"];
  assert.deepEqual(widgetsForSection("overview", widgets), widgets);
  assert.deepEqual(widgetsForSection("chat", widgets), ["chat","events"]);
  assert.deepEqual(widgetsForSection("diagnostics", widgets), ["logs","metrics","updates"]);
  assert.equal(homeSection(url("/?section=chat#alarms")), "schedule");
  assert.equal(homeSection(url("/#alarms")), "schedule");
  assert.equal(homeSection(url("/#timers")), "schedule");
  assert.equal(homeSection(url("/#reminders")), "schedule");
});
test("installed, catalog and updates categories use the existing inventory filter semantics", () => {
  assert.equal(catalogFilter("installed", "all"), "installed");
  assert.equal(catalogFilter("catalog", "installed"), "available");
  assert.equal(catalogFilter("catalog", "all"), "all");
  assert.equal(catalogFilter("updates", "all"), "updates");
});
test("AI_SECTIONS defines all four AI subsections with icons", () => {
  assert.deepEqual(AI_SECTIONS.map(([id]) => id), ["profiles", "providers", "characters", "memory"]);
  assert.ok(sectionTabs("", AI_SECTIONS).every((tab) => Boolean(tab.glyph)));
});
