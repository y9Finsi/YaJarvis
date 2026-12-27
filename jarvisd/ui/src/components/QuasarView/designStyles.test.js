import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { parse as parseSvelte } from "svelte/compiler";

// Static stylesheet contracts, not rendered screenshots or browser-computed styles.
// PostCSS is resolved from Vite's normal dependency tree (no new package).
const require = createRequire(import.meta.url);
const { parse } = createRequire(require.resolve("vite/package.json"))("postcss");
const uiRoot = resolve(import.meta.dirname, "../..");
const read = (file) => readFileSync(resolve(uiRoot, file), "utf8");

const quasar = parse(read("components/QuasarView/quasar.css"));
const selectSource = read("components/SelectMenu.svelte");
const menu = parse(selectSource.match(/<style>([\s\S]*?)<\/style>/)[1]);
const wake = parse(read("routes/profiles/[id]/components/ProfileBasics/ProfileBasics.module.css"));

function rules(ast, predicate) {
  const found = [];
  ast.walkRules(rule => { if (predicate(rule)) found.push(rule); });
  return found;
}

function declaration(rule, name) {
  return rule.nodes.findLast(node => node.type === "decl" && node.prop === name)?.value;
}

function one(ast, predicate, description) {
  const found = rules(ast, predicate);
  assert.ok(found.length, description);
  return found[0];
}

function selectorContains(rule, ...parts) {
  return rule.selectors.some(selector => parts.every(part => selector.includes(part)));
}

const baseTokens = one(quasar, rule => declaration(rule, "--q-bg"), "theme palette");
const token = name => declaration(baseTokens, name);
const compact = value => value.replace(/\s+/g, "");

// Palette contrast is calculated from explicit RGB roles. This checks those roles,
// not the effects of inherited opacity, blending or other production styles.
function rgb(color) {
  assert.match(color, /^#[0-9a-f]{6}$/i, "explicit six-digit theme role");
  return color.slice(1).match(/../g).map(value => parseInt(value, 16) / 255);
}

function luminance(channels) {
  return channels.reduce((total, value, i) => {
    const linear = value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4;
    return total + linear * [.2126, .7152, .0722][i];
  }, 0);
}

function contrast(a, b) {
  const [light, dark] = [luminance(rgb(a)), luminance(rgb(b))].sort((a, b) => b - a);
  return (light + .05) / (dark + .05);
}

test("single select explicitly paints its dropdown chevron; multisize lists stay arrowless", () => {
  const single = one(quasar, rule => selectorContains(rule, "select", ":not([multiple])") &&
    declaration(rule, "appearance") === "none", "closed-select appearance role");
  assert.ok(single.selector.includes(".qview") && single.selector.includes(".q-settings-overlay"));
  assert.match(declaration(single, "background-image") ?? "", /data:image\/svg\+xml/);
  assert.equal(declaration(single, "background-repeat"), "no-repeat");
  assert.equal(declaration(single, "background-size"), "16px");
  assert.match(declaration(single, "background-position"), /right.*center/);

  const multi = one(quasar, rule => selectorContains(rule, "select", "[multiple]", "[size]") &&
    declaration(rule, "background-image") === "none", "expanded-list role has no chevron");
  assert.equal(declaration(multi, "height"), "auto");
});

test("gear uses compact role; narrow/coarse minimum touch size is 44px", () => {
  const gear = one(quasar, rule => selectorContains(rule, ".q-header-gear") &&
    declaration(rule, "width"), "gear geometry");
  for (const property of ["width", "height", "min-width", "min-height"])
    assert.equal(declaration(gear, property), "var(--q-compact-h)", property);
  const mobile = one(quasar, rule => rule.parent?.type === "atrule" &&
    rule.parent.name === "media" && rule.parent.params.includes("max-width") &&
    rule.parent.params.includes("pointer: coarse") &&
    declaration(rule, "--q-compact-h"), "narrow and coarse pointer token override");
  assert.ok(parseFloat(declaration(mobile, "--q-compact-h")) >= 44);
  assert.ok(parseFloat(token("--q-compact-h")) >= 24);
});

test("neutral hover never hides the selected treatment of shared controls", () => {
  const families = [
    { part: ".q-pill-btn):hover", state: "[aria-pressed=true]" },
    { part: ".btn:hover", state: "[aria-pressed=true]" },
    { part: ".btn.ghost:hover", state: "[aria-expanded=true]" },
    { part: ".q-icon-btn-sm):hover", state: "[aria-pressed=true]" },
    { part: ".ib:hover", state: ".on" },
    { part: ".q-editor-seg) button:hover", state: "[aria-selected=true]" },
    { part: ".seg button:hover", state: ".on" },
    { part: ".q-chip:hover", state: "[aria-current=page]" },
  ];
  for (const { part, state } of families) {
    const selectors = rules(quasar, rule =>
      ["var(--q-btn-hover)", "var(--q-btn-bg)"].includes(declaration(rule, "background")))
      .flatMap(rule => rule.selectors)
      .filter(selector => selector.includes(part));
    assert.ok(selectors.length, part);
    assert.ok(selectors.every(selector => {
      // The neutral hover rule excludes this state, rather than relying on
      // source order against a more specific :hover selector.
      return [...selector.matchAll(/:not\(([^()]*)\)/g)].some(match =>
        compact(match[1]).split(",").includes(state));
    }), part + " must exclude selected state from ordinary hover");
  }
  assert.ok(rules(quasar, rule => selectorContains(rule, "aria-pressed=true") &&
    declaration(rule, "background") === "var(--q-selected-bg)").length > 0);
});

test("dropdown distinguishes the keyboard-active row from the committed selection", () => {
  // The actual component maps these independently; keyboard navigation must
  // keep an active indicator even while another option remains selected.
  assert.match(selectSource, /aria-selected=\{item\.option\.selected\}/);
  assert.match(selectSource, /data-active=\{i === active/);
  const active = one(menu, rule => selectorContains(rule, ".sm-opt[data-active]"),
    "independent active-row rule");
  assert.match(declaration(active, "box-shadow") ?? "", /inset.*(?:2px|3px).*--q-focus/);
  const selected = one(menu, rule => rule.selectors.includes(".sm-opt[aria-selected=true]") &&
    declaration(rule, "background"), "selected-row fill");
  assert.match(declaration(selected, "background"), /--q-selected-bg/);
  const selectedActive = one(menu,
    rule => selectorContains(rule, ".sm-opt[aria-selected=true][data-active]"),
    "selected-and-active row");
  assert.match(compact(declaration(selectedActive, "background") ?? ""), /var\(--q-selected-bg,var\(--raise2\)\)/,
    "stock dropdown keeps its focus background even without Quasar variables");
});

test("disabled wake-word explanation remains readable and is not dimmed with the switch", () => {
  const row = one(wake, rule => selectorContains(rule, ":global(.qview)", ".wakeItem.disabled") &&
    declaration(rule, "opacity"), "Quasar disabled row opacity override");
  assert.equal(declaration(row, "opacity"), "1");
  assert.ok(selectorContains(row, ":global(.q-settings-overlay)"), "same role in overlay");
  const hint = one(wake, rule => selectorContains(rule, ":global(.qview)", ".wakeItem.disabled", ".wakeNote"),
    "Quasar disabled reason role");
  assert.equal(declaration(hint, "color"), "var(--q-text-2)");
  assert.ok(contrast(token("--q-text-2"), token("--q-bg")) >= 4.5);
  assert.ok(contrast(token("--q-text-2"), token("--q-card")) >= 4.5);
  const switchDisabled = one(quasar, rule => selectorContains(rule, ".sw:has(input:disabled)"),
    "disabled switch is independently dimmed");
  assert.ok(parseFloat(declaration(switchDisabled, "opacity")) < 1);
});

test("invalid field keeps the error edge while focused; focus and error roles contrast", () => {
  const invalid = one(quasar, rule => selectorContains(rule, "[aria-invalid=true]", ":focus") &&
    declaration(rule, "border-color"), "error state explicitly covers focus");
  assert.equal(declaration(invalid, "border-color"), "var(--q-bad)");
  const focus = one(quasar, rule => selectorContains(rule, ".q-input:focus") &&
    declaration(rule, "box-shadow"), "field focus ring");
  assert.match(declaration(focus, "box-shadow"), /--q-focus/);
  assert.ok(contrast(token("--q-bad"), token("--q-input")) >= 3);
  assert.ok(contrast(token("--q-focus"), token("--q-input")) >= 3);
  assert.ok(contrast(token("--q-field-border"), token("--q-input")) >= 3);
});

test("long settings labels wrap in a two-column form instead of ellipsizing", () => {
  const label = one(quasar, rule => rule.parent?.type === "atrule" &&
    rule.parent.name === "container" &&
    selectorContains(rule, "#view.settings-list", ".sec-b>.f", ">label:first-child") &&
    declaration(rule, "white-space"), "Quasar form label container-query override");
  assert.equal(declaration(label, "white-space"), "normal");
  assert.equal(declaration(label, "overflow"), "visible");
  assert.equal(declaration(label, "overflow-wrap"), "anywhere");
});


function markup(path) {
  return parseSvelte(read("components/" + path), { modern: true }).fragment;
}

function descendants(node, predicate) {
  const found = [];
  const seen = new WeakSet();
  function visit(value) {
    if (!value || typeof value !== "object" || seen.has(value)) return;
    seen.add(value);
    if (predicate(value)) found.push(value);
    for (const child of Object.values(value)) visit(child);
  }
  visit(node);
  return found;
}

function attribute(element, name) {
  return element.attributes?.find(attr => attr.type === "Attribute" && attr.name === name);
}

function textAttribute(element, name) {
  const value = attribute(element, name)?.value;
  return Array.isArray(value) && value.every(part => part.type === "Text")
    ? value.map(part => part.data).join("") : undefined;
}

function classBranches(element) {
  const text = textAttribute(element, "class");
  if (text !== undefined) return [text.split(/\s+/)];
  const value = attribute(element, "class")?.value;
  const expression = (Array.isArray(value) ? value[0] : value)?.expression;
  if (expression?.type === "ConditionalExpression") {
    const { consequent, alternate } = expression;
    if ([consequent, alternate].every(branch => branch.type === "Literal" && typeof branch.value === "string"))
      return [consequent.value.split(/\s+/), alternate.value.split(/\s+/)];
  }
  return [];
}

test("focus-only compact stop is mounted outside the widget grid and cannot match the empty-bar CSS guard", () => {
  const shell = markup("QuasarView/QuasarShell.svelte");
  const bar = descendants(shell, el => el.type === "RegularElement" &&
    classBranches(el).some(classes => classes.includes("q-nav-ambient")))[0];
  assert.ok(bar, "shell owns the ambient bar, not a removable dashboard widget");
  const compact = descendants(bar, el => el.type === "Component" && el.name === "ProactiveEvents")[0];
  assert.ok(compact && attribute(compact, "compact") && attribute(compact, "inBar"));

  const events = markup("ProactiveEvents.svelte");
  const focus = events.nodes.find(el => el.type === "Component" && el.name === "ManualFocus");
  assert.ok(focus && attribute(focus, "compact") && attribute(focus, "inBar"),
    "ManualFocus is mounted independently of the conditional events panel");
  const marker = descendants(markup("ManualFocus.svelte"), el => el.type === "RegularElement" &&
    el.attributes?.some(attr => attr.type === "ClassDirective" &&
      attr.name === "manual-focus-bar" && attr.expression?.name === "inBar"));
  assert.ok(marker.length, "focus-only bar marker exists in actual markup");

  const visible = one(quasar, rule => rule.selectors.includes(".q-nav-ambient"), "ambient bar layout");
  assert.equal(declaration(visible, "display"), "flex");
  const hideSelectors = rules(quasar, rule => declaration(rule, "display") === "none")
    .flatMap(rule => rule.selectors).filter(selector => selector.includes(".q-nav-ambient"));
  assert.ok(hideSelectors.length, "empty bar is intentionally hidden");
  for (const selector of hideSelectors) {
    if (selector === ".q-nav-ambient:empty") continue;
    const excludedContent = selector.match(/:not\(:has\(([^()]*)\)\)/)?.[1]?.split(",").map(value => value.trim());
    assert.ok(excludedContent?.includes(".manual-focus-bar"), "nonempty focus-only bar must not match: " + selector);
  }
});

test("direct shared focus, events and speech controls retain Quasar role aliases and Stock buttons", () => {
  for (const path of ["ManualFocus.svelte", "ProactiveEvents.svelte"]) {
    const ast = markup(path);
    const buttons = descendants(ast, el => el.type === "RegularElement" && el.name === "button");
    assert.ok(buttons.length, path);
    for (const button of buttons) {
      const branches = classBranches(button);
      assert.ok(branches.length && branches.every(classes => classes.includes("q-btn")), path + ": all rendered button variants use q-btn");
      assert.ok(branches.some(classes => classes.includes("btn")), path + ": Stock standalone button alias");
    }
    const periods = descendants(ast, el => el.type === "RegularElement" && el.name === "select");
    assert.ok(periods.length && periods.every(el => classBranches(el).some(classes => classes.includes("q-input"))),
      path + ": period selects use shared field and chevron roles");
    const alerts = descendants(ast, el => el.type === "RegularElement" && textAttribute(el, "role") === "alert");
    assert.ok(alerts.length && alerts.every(el => classBranches(el).some(classes => classes.includes("err"))),
      path + ": errors use shared readable error text");
  }
  const speech = markup("SpeechQuality/SpeechQuality.svelte");
  const refresh = descendants(speech, el => el.type === "RegularElement" && el.name === "button" &&
    attribute(el, "onclick")?.value?.expression?.name === "refresh")[0];
  assert.ok(refresh && classBranches(refresh).some(classes => classes.includes("btn") && classes.includes("q-btn")),
    "speech refresh directly uses both roles outside reused route content");
});
