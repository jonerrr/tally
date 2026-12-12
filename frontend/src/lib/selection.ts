export type SelectionAnchor = {
  id: string;
  base: Set<string>;
  mode: 'add' | 'remove';
};

export function applyRange(
  checked: Set<string>,
  rows: { id: string }[],
  id: string,
  anchor: SelectionAnchor
): boolean {
  const start = rows.findIndex((row) => row.id === anchor.id);
  const end = rows.findIndex((row) => row.id === id);
  if (start < 0 || end < 0) return false;
  const range = rows.slice(Math.min(start, end), Math.max(start, end) + 1);
  checked.clear();
  for (const item of anchor.base) checked.add(item);
  for (const row of range) {
    if (anchor.mode === 'add') checked.add(row.id);
    else checked.delete(row.id);
  }
  return true;
}
