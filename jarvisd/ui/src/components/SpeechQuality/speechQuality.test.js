import test from "node:test";
import assert from "node:assert/strict";
import { readInitialAudio, readVqeStatus, measurement } from "./speechQuality.js";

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
