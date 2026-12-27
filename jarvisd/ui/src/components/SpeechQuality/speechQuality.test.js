import test from "node:test";
import assert from "node:assert/strict";
import { readInitialAudio, readVqeStatus, readVoiceInput, measurement, amplitudeMeasurement, gainMeasurement } from "./speechQuality.js";

test("initial audio contract preserves real zero and missing fields without coercion", () => {
  assert.equal(readInitialAudio({}), null);
  const fresh = readInitialAudio({initial_audio:{activations:0,aborted:0,last:null}});
  assert.equal(fresh.activations,0);
  assert.equal(fresh.aborted,0);
  assert.equal(fresh.last,null);
  assert.equal(measurement(fresh.activations),"0");
  assert.equal(measurement(fresh.totalFedMs,"мс"),"Нет измерения");
  const demo = readInitialAudio({initial_audio:{
    activations:4,aborted:1,total_fed_ms:1200,total_dropped_hold_ms:35,
    last:{preroll_ms:1000,preroll_fed_ms:250,hold_ms:50,fed_ms:300,dropped_preroll_ms:750,dropped_hold_ms:0,aborted:false,has_wake_reply:true,
      heard_input:true,transcript:"SYNTHETIC_IGNORED",raw_audio:[1,2]},
  }});
  assert.deepEqual(demo.last,{prerollMs:1000,prerollFedMs:250,holdMs:50,fedMs:300,droppedPrerollMs:750,droppedHoldMs:0,aborted:false,hasWakeReply:true});
  assert.equal(measurement(demo.last.droppedHoldMs,"мс"),"0 мс");
  assert.equal(JSON.stringify(demo).includes("SYNTHETIC_IGNORED"),false);
});

test("incomplete or malformed measurements remain unavailable", () => {
  const a=readInitialAudio({initial_audio:{activations:"12",aborted:true,last:{fed_ms:-1,hold_ms:NaN,preroll_ms:null,dropped_hold_ms:0,aborted:"true"}}});
  assert.equal(a.activations,null);
  assert.equal(a.aborted,null);
  assert.equal(a.last.fedMs,null);
  assert.equal(a.last.holdMs,null);
  assert.equal(a.last.prerollMs,null);
  assert.equal(a.last.droppedHoldMs,0);
  assert.equal(a.last.aborted,null);
  assert.equal(measurement(undefined),"Нет измерения");
});

test("unavailable VQE defaults are not treated as actual zero counters", () => {
  assert.equal(readVqeStatus(null),null);
  assert.equal(readVqeStatus({available:false,frames:0,xruns:0,reopens:0}),null);
  assert.equal(readVqeStatus({available:true,frames:0,xruns:0,reopens:0,ref_active:false}).xruns,null);
  const v=readVqeStatus({available:true,frames:100,xruns:0,reopens:2,fallback_raw:true,degraded:true,ref_active:false,device:"IGNORED",reason:"IGNORED"});
  assert.deepEqual(v,{frames:100,xruns:0,reopens:2,fallbackRaw:true,degraded:true,refActive:false});
  assert.equal(readVqeStatus({available:true,frames:5}).xruns,null);
  assert.equal(readVqeStatus({available:true,frames:5,ref_active:"false"}).refActive,null);
});


test("foreground voice projection ignores other hardware fields and unavailable stages", () => {
  assert.equal(readVoiceInput({}),null);
  assert.equal(readVoiceInput({voice_input:null}),null);
  assert.equal(readVoiceInput({voice_input:{scope:"ambient",provider_input:{samples:32000}}}),null);
  const actual = readVoiceInput({unrelated:"DO_NOT_RENDER", voice_input:{
    scope:"foreground_listening_only",sampling:true,global_gain_db:12,ai_boost_db:10,
    vqe_input:{samples:32000,peak:32768,rms:14999.2,near_clip_samples:7,raw_audio:"DO_NOT_RENDER"},
    global_gain_output:{samples:32000,peak:32745,rms:18000.3,near_clip_samples:15},
    aec_output:{samples:0,peak:0,rms:null,near_clip_samples:0},
    provider_input:{samples:0,peak:0,rms:null,near_clip_samples:0},
    advice:{code:"DO_NOT_RENDER"},text:"DO_NOT_RENDER"
  }});
  assert.equal(actual.measured,true);
  assert.equal(actual.sampling,true);
  assert.equal(actual.gainDb,12);
  assert.equal(actual.boostDb,10);
  assert.deepEqual(actual.stages.map(s=>s.key),["vqe_input","global_gain_output","aec_output","provider_input"]);
  assert.deepEqual(actual.stages[0].level,{samples:32000,peak:32768,rms:14999.2,nearClipSamples:7});
  assert.equal(actual.stages[2].level,null);
  assert.equal(actual.stages[3].level,null);
  assert.equal(JSON.stringify(actual).includes("DO_NOT_RENDER"),false);
});

test("zero amplitude from measured samples is real; invalid amplitude and impossible near-clip counts are not", () => {
  const row = readVoiceInput({voice_input:{scope:"foreground_listening_only",sampling:false,
    vqe_input:{samples:160,peak:0,rms:0,near_clip_samples:0},
    provider_input:{samples:160,peak:99999,rms:"0",near_clip_samples:161}
  }});
  assert.deepEqual(row.stages[0].level,{samples:160,peak:0,rms:0,nearClipSamples:0});
  assert.deepEqual(row.stages[3].level,{samples:160,peak:null,rms:null,nearClipSamples:null});
  assert.equal(amplitudeMeasurement(0),"0");
  assert.equal(amplitudeMeasurement(12.5),"12,5");
  assert.equal(amplitudeMeasurement(null),"Нет измерения");
  assert.equal(amplitudeMeasurement(-1),"Нет измерения");
  assert.equal(gainMeasurement(-3),"-3 дБ");
  assert.equal(gainMeasurement("3"),"Нет измерения");
  assert.equal(readVoiceInput({voice_input:{scope:"foreground_listening_only",sampling:true,
    vqe_input:{samples:0,peak:0,rms:null,near_clip_samples:0}}}).measured,false);
});
