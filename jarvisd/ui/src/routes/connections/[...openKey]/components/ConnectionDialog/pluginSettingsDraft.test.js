import test from "node:test";
import assert from "node:assert/strict";
import { acknowledgeSettings, reconcileSettings, equalSetting } from "./pluginSettingsDraft.js";
const fields = [{key:"greeting",type:"text"}, {key:"password",type:"password"}, {key:"rows",type:"table"}];
const normalize = (type,value) => type === "password" ? String(value ?? "").trim() : value;

test("acknowledged settings clear sent password; no password is retained in baseline", () => {
  const draft = { greeting: "sent", password: "synthetic", rows: [{ id: 1 }] };
  const baseline = acknowledgeSettings(fields,draft,{ greeting:"sent",password:"synthetic",rows:[{id:1}] },normalize);
  assert.equal(draft.password, "");
  assert.deepEqual(baseline,{ greeting:"sent",rows:[{id:1}] });
  assert.equal(equalSetting(draft.rows,baseline.rows),true);
});

test("readback reconciles accepted values but preserves newer edits including a new unsent password", () => {
  const draft = { greeting: "new edit", password: "new synthetic", rows: [{ id: 1 }] };
  const baseline = acknowledgeSettings(fields,draft,{ greeting:"sent",password:"prior synthetic",rows:[{id:1}] },normalize);
  reconcileSettings(fields,draft,baseline, f => f.key === "rows" ? [{id:2}] : "server value",normalize);
  assert.deepEqual(draft,{ greeting:"new edit",password:"new synthetic",rows:[{id:2}] });
});
