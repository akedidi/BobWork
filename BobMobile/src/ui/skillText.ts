/** React Native text selections use UTF-16 offsets, like String.slice. Never truncate pasted instructions. */
export function pasteSkillText(text: string, pasted: string, selection: { start: number; end: number }): { text: string; selection: { start: number; end: number } } {
  const start = Math.max(0, Math.min(text.length, selection.start))
  const end = Math.max(start, Math.min(text.length, selection.end))
  const next = text.slice(0, start) + pasted + text.slice(end)
  if (next.length > 24000) throw new Error('skill-too-long')
  const cursor = start + pasted.length
  return { text: next, selection: { start: cursor, end: cursor } }
}
