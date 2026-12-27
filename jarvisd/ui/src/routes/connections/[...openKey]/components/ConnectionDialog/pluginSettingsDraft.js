// Acknowledged values are a local baseline until readback succeeds. Passwords must never enter it.
export function equalSetting(a, b) {
  if (Object.is(a, b)) return true;
  return Array.isArray(a) && Array.isArray(b) && JSON.stringify(a) === JSON.stringify(b);
}

export function acknowledgeSettings(fields, draft, submitted, normalize) {
  const baseline = {};
  for (const { key, type } of fields) {
    if (!Object.hasOwn(submitted, key)) continue;
    if (type === "password") {
      if (equalSetting(normalize(type, draft[key]), submitted[key])) draft[key] = "";
    } else baseline[key] = submitted[key];
  }
  return baseline;
}

export function reconcileSettings(fields, draft, baseline, initialValue, normalize) {
  for (const field of fields) {
    const { key, type } = field;
    if (!Object.hasOwn(baseline, key)) continue;
    if (equalSetting(normalize(type, draft[key]), baseline[key])) draft[key] = initialValue(field);
  }
}
