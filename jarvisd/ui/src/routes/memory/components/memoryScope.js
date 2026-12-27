// The server supplies the exact scope it used. Older cores can only be
// checked against the selected profile as of the GET request.
export function memoryScope(data, activeAtRequest) {
  if (typeof data?.profile_id === "string") return data.profile_id;
  return data?.settings?.separate ? (activeAtRequest || null) : "";
}

export function scopedMemoryBody(profileScope, body) {
  return profileScope === null ? body : { ...body, expected_profile: profileScope };
}

export function scopedMemoryQuery(profileScope, init = {}) {
  const query = new URLSearchParams(init);
  if (profileScope !== null) query.set("expected_profile", profileScope);
  return query.toString();
}

export function memoryDraftChanged(newFact, editor, draft) {
  if (newFact.trim()) return true;
  if (!editor) return false;
  return editor.kind === "summary" ? draft !== editor.original : draft.trim() !== editor.original.trim();
}
