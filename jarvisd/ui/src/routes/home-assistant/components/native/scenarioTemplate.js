// Only template actions with an empty light selection are optional.
// This marker is a draft detail; it never becomes a stored action property.
export function scenarioTemplateDraft(template, existing, { nativeLights, haLights }) {
  const stored = existing.find(({ id }) => id === template.id);
  const copy = JSON.parse(JSON.stringify(stored || template));
  if (stored) return copy;
  copy.actions = (copy.actions || []).map((action) => {
    if (action.type !== "device" || action.devices?.length) return action;
    if (!nativeLights && haLights) {
      return { type: "ha", entities: [], command: action.command, optionalTemplateLight: true };
    }
    return { ...action, devices: [], optionalTemplateLight: true };
  });
  return copy;
}

export function removeUnusedTemplateLights(actions) {
  return actions.flatMap(({ optionalTemplateLight, ...action }) => {
    if (!optionalTemplateLight) return [action];
    const targets = action.type === "ha" ? action.entities : action.devices;
    return targets?.length ? [action] : [];
  });
}
