export function toggleRange(
  checked: Set<string>, rows: { id: string }[], id: string, anchor: string | null, extend: boolean
) {
  const start = extend ? rows.findIndex((row) => row.id === anchor) : -1;
  const end = rows.findIndex((row) => row.id === id);
  if (end < 0) return anchor;
  const range = start < 0 ? [rows[end]] : rows.slice(Math.min(start, end), Math.max(start, end) + 1);
  const enable = !checked.has(id);
  for (const row of range) {
    if (enable) checked.add(row.id);
    else checked.delete(row.id);
  }
  return start < 0 ? id : anchor;
}
