import assert from "node:assert/strict";
import { test } from "node:test";
import { removeUnusedTemplateLights, scenarioTemplateDraft } from "./scenarioTemplate.js";

const template = { id: "morning", name: "Утро", enabled: true, actions: [
  { type: "device", devices: [], command: { on: true } },
  { type: "briefing", sources: ["weather"] },
] };

test("loading a template never selects lights or sends an empty HA action", () => {
  for (const nativeLights of [true, false]) {
    const draft = scenarioTemplateDraft(template, [], { nativeLights, haLights: true });
    const light = draft.actions[0];
    const property = nativeLights ? "devices" : "entities";
    assert.deepEqual(light[property], []);
    assert.deepEqual(removeUnusedTemplateLights(draft.actions), [template.actions[1]]);
    light[property].push("selected-light");
    const selected = removeUnusedTemplateLights(draft.actions)[0];
    assert.deepEqual(selected[property], ["selected-light"]);
    assert.ok(!("optionalTemplateLight" in selected));
  }
  assert.deepEqual(template.actions[0].devices, []);
});

test("an installed template opens the user's saved scenario, including disabled state", () => {
  const customized = { ...template, enabled: false, last_run: 123, actions: [{ type: "say", text: "Custom" }] };
  const draft = scenarioTemplateDraft(template, [customized], { nativeLights: true, haLights: true });
  assert.deepEqual(draft, customized);
  draft.actions[0].text = "draft";
  assert.equal(customized.actions[0].text, "Custom");
});
