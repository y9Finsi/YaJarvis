export const CHARACTER_MAX_BYTES = 20_000;

export const characterBytes = (text) => new TextEncoder().encode(text.trim()).length;
export const canSaveCharacter = (name, bytes) => {
  const count = [...name.trim()].length;
  return count >= 1 && count <= 40 && bytes >= 1 && bytes <= CHARACTER_MAX_BYTES;
};
