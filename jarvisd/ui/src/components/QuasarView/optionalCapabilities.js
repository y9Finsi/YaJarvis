// Only the documented v1 optional contract is understood; absent or future schemas are inert.
export function optionalCapabilityStatus(state, name) {
  const capability = state?.capabilities?.[name];
  if (capability?.version !== "1.0") return "unsupported";
  return capability.available === true ? "available" : "unavailable";
}

export function canShowMacTasks(state) {
  return optionalCapabilityStatus(state, "mac") === "available" &&
    state?.audience === "owner_only" && state?.private_mode?.active !== true;
}

// A prepared consent must refer to the current, server-advertised exact scope.
export function ambientConsentFields(state, route) {
  const cap = state?.capabilities?.ambient;
  const profile = state?.profiles?.find(item => item.id === state?.active);
  const scope = state?.ambient && Object.hasOwn(state.ambient, "consent_scope")
    ? state.ambient.consent_scope : cap?.consent_scope;
  const generation = n => Number.isSafeInteger(n) && n >= 0;
  if (cap?.version !== "1.0" || cap.available !== true || cap.scope_bound_consent !== true ||
      !profile?.id || typeof profile.id !== "string" || scope?.profile !== profile.id ||
      typeof scope.engine !== "string" || scope.engine !== (profile.engine ?? "") ||
      !generation(scope.route_generation) || !generation(scope.audience_generation) ||
      typeof route?.destination !== "string" || !route.destination.trim()) return null;
  return { expected_profile: scope.profile, expected_engine: scope.engine,
    route_generation: scope.route_generation, audience_generation: scope.audience_generation,
    expected_stt_destination: route.destination };
}

export function ambientConsentScope(state, route, endpoint, focused) {
  const fields = ambientConsentFields(state, route);
  if (!fields) return "";
  return JSON.stringify([fields, route.id, state?.audience, endpoint, focused]);
}
