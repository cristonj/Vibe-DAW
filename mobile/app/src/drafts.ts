/** Unsent Producer messages, kept by song and thread. */
export type Drafts = Record<string, string>;
const LIMIT = 40;
export const draftKey = (song: string, thread: string | null) =>
  song + "/" + (thread ?? "new");
export function withDraft(drafts: Drafts, key: string, text: string): Drafts {
  const { [key]: _, ...rest } = drafts;
  if (!text.trim()) return rest;
  // Newest last, so the oldest go first when there are too many.
  return Object.fromEntries(
    [...Object.entries(rest), [key, text]].slice(-LIMIT),
  );
}
/** What the composer opens with: unsent text, plus a mention added on the way in. */
export function openingText(saved: string, mention = "") {
  if (!saved.trim() || saved.includes(mention.trim())) return saved || mention;
  return saved.trimEnd() + " " + mention;
}
/** Saved text comes from an earlier version, so check it. */
export function readDrafts(value: unknown): Drafts {
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  return Object.fromEntries(
    Object.entries(value).filter(([, text]) => typeof text === "string"),
  ) as Drafts;
}
