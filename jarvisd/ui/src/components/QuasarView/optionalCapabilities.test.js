import test from "node:test";
import assert from "node:assert/strict";
import { optionalCapabilityStatus, canShowMacTasks, ambientConsentScope, ambientConsentFields } from "./optionalCapabilities.js";

test("optional capabilities reject absent and future schemas, even with available true", () => {
  for (const name of ["private_mode", "persona", "quiet_hours", "mac"]) {
    for (const capability of [undefined, { available: true }, {version:"2.0",available:true}]) {
      assert.equal(optionalCapabilityStatus({capabilities:{[name]:capability}},name),"unsupported");
    }
    assert.equal(optionalCapabilityStatus({capabilities:{[name]:{version:"1.0",available:false}}},name),"unavailable");
    assert.equal(optionalCapabilityStatus({capabilities:{[name]:{version:"1.0",available:true}}},name),"available");
  }
});

test("Mac tasks require known supported contract and explicit owner audience outside private session", () => {
  const owner = {capabilities:{mac:{version:"1.0",available:true}},audience:"owner_only"};
  assert.equal(canShowMacTasks(owner),true);
  assert.equal(canShowMacTasks({...owner,audience:"guest"}),false);
  assert.equal(canShowMacTasks({...owner,audience:undefined}),false);
  assert.equal(canShowMacTasks({...owner,private_mode:{active:true}}),false);
  assert.equal(canShowMacTasks({...owner,capabilities:{mac:{version:"2.0",available:true}}}),false);
  assert.equal(canShowMacTasks({...owner,capabilities:{mac:{version:"1.0",available:false}}}),false);
});


const scope = {profile:"p1",engine:"gemini",route_generation:1,audience_generation:5};
const state = { active:"p1", profiles:[{id:"p1",engine:"gemini"},{id:"p2",engine:"gemini"}], audience:"owner_only",
  capabilities:{ambient:{version:"1.0",available:true,scope_bound_consent:true,consent_scope:scope}} };
const route = {id:"rnnt",destination:"on speaker"};

test("prepared ambient consent changes with profile, engine, exact route and live generations", () => {
  const fingerprint = ambientConsentScope(state,route,"",false);
  assert.ok(fingerprint);
  assert.equal(ambientConsentScope({...state,sys:{uptime_s:100}},route,"",false),fingerprint);
  for (const changed of [
    {...state,active:"p2"}, {...state,profiles:[{id:"p1",engine:"chatgpt"}]}, {...state,audience:"guest"},
    {...state,ambient:{consent_scope:{...scope,route_generation:2}}},
    {...state,ambient:{consent_scope:{...scope,audience_generation:6}}},
  ]) assert.notEqual(ambientConsentScope(changed,route,"",false),fingerprint);
  assert.notEqual(ambientConsentScope(state,{...route,destination:"LAN"},"",false),fingerprint);
  assert.notEqual(ambientConsentScope(state,route,"synthetic endpoint",false),fingerprint);
  assert.notEqual(ambientConsentScope(state,route,"",true),fingerprint);
});

test("consent fields reject stale and malformed scope, prefer live status over startup", () => {
  assert.deepEqual(ambientConsentFields(state,route),{
    expected_profile:"p1",expected_engine:"gemini",route_generation:1,audience_generation:5,
    expected_stt_destination:"on speaker"
  });
  const live = {...scope,route_generation:3};
  assert.equal(ambientConsentFields({...state,ambient:{consent_scope:live}},route).route_generation,3);
  for (const invalid of [null, {}, {...scope,profile:"p2"}, {...scope,engine:"different"},
    {...scope,route_generation:-1},{...scope,route_generation:1.2},
    {...scope,audience_generation:Number.MAX_SAFE_INTEGER+1},{...scope,audience_generation:"5"}])
    assert.equal(ambientConsentFields({...state,ambient:{consent_scope:invalid}},route), null);
  for (const cap of [{...state.capabilities.ambient,scope_bound_consent:false},{...state.capabilities.ambient,version:"2.0"}])
    assert.equal(ambientConsentFields({...state,capabilities:{ambient:cap}},route),null);
  assert.equal(ambientConsentFields(state,{id:"rnnt",destination:""}),null);
});
