import type { PublishedChannel, UnpublishedEntry, UnpublishedGroup } from './editor';

export const ROW_HEIGHT = 52;

export type LineupListRow =
  | {
      kind: 'group';
      key: string;
      group: UnpublishedGroup;
      groupIndex: number;
      collapsed: boolean;
      overlapping: boolean;
    }
  | {
      kind: 'entry';
      key: string;
      group: UnpublishedGroup;
      groupIndex: number;
      entry: UnpublishedEntry;
      entryIndex: number;
      number: string;
    }
  | {
      kind: 'empty-group';
      key: string;
      group: UnpublishedGroup;
      groupIndex: number;
    }
  | {
      kind: 'removed-header';
      key: string;
      count: number;
    }
  | {
      kind: 'removed';
      key: string;
      channel: PublishedChannel;
    };

export type DragState =
  | {
      mode: 'entry';
      entryIds: string[];
      label: string;
      pointerId: number;
      startX: number;
      startY: number;
      clientX: number;
      clientY: number;
      active: boolean;
    }
  | {
      mode: 'group';
      groupId: string;
      label: string;
      pointerId: number;
      startX: number;
      startY: number;
      clientX: number;
      clientY: number;
      active: boolean;
    };

export type DropPreview =
  | {
      mode: 'entry';
      groupId: string;
      insertIndex: number;
      indicatorY: number | null;
      highlightGroupId: string | null;
    }
  | {
      mode: 'group';
      targetIndex: number;
      indicatorY: number;
    };

export type GroupRange = {
  groupId: string;
  startRow: number;
  endRow: number;
};

export function computeDrop(
  clientY: number,
  viewportTop: number,
  scrollTop: number,
  currentDrag: DragState,
  rows: LineupListRow[],
  groups: UnpublishedGroup[],
  lineupRowCount: number,
  groupRanges: GroupRange[]
): DropPreview | null {
  if (lineupRowCount === 0) return null;
  const contentY = Math.max(0, Math.min(lineupRowCount * ROW_HEIGHT, clientY - viewportTop + scrollTop));

  if (currentDrag.mode === 'group') {
    const fromIndex = groupRanges.findIndex((range) => range.groupId === currentDrag.groupId);
    let targetIndex = groupRanges.length;
    let indicatorY = lineupRowCount * ROW_HEIGHT;
    for (let i = 0; i < groupRanges.length; i += 1) {
      const range = groupRanges[i];
      const midY = ((range.startRow + range.endRow) * ROW_HEIGHT) / 2;
      if (contentY < midY) {
        targetIndex = i;
        indicatorY = range.startRow * ROW_HEIGHT;
        break;
      }
    }
    if (fromIndex >= 0 && (targetIndex === fromIndex || targetIndex === fromIndex + 1)) {
      return null;
    }
    return { mode: 'group', targetIndex, indicatorY };
  }

  if (contentY >= lineupRowCount * ROW_HEIGHT) {
    const last = groups[groups.length - 1];
    if (!last) return null;
    return {
      mode: 'entry',
      groupId: last.id,
      insertIndex: last.entries.length,
      indicatorY: lineupRowCount * ROW_HEIGHT,
      highlightGroupId: null
    };
  }

  const rowIdx = Math.min(lineupRowCount - 1, Math.max(0, Math.floor(contentY / ROW_HEIGHT)));
  const targetRow = rows[rowIdx];
  if (!targetRow) return null;

  if (targetRow.kind === 'empty-group') {
    return {
      mode: 'entry',
      groupId: targetRow.group.id,
      insertIndex: 0,
      indicatorY: null,
      highlightGroupId: targetRow.group.id
    };
  }

  if (targetRow.kind === 'group') {
    const offsetInRow = contentY - rowIdx * ROW_HEIGHT;
    if (targetRow.groupIndex > 0 && offsetInRow < 14) {
      const prevGroup = groups[targetRow.groupIndex - 1];
      return {
        mode: 'entry',
        groupId: prevGroup.id,
        insertIndex: prevGroup.entries.length,
        indicatorY: rowIdx * ROW_HEIGHT,
        highlightGroupId: null
      };
    }
    if (targetRow.collapsed) {
      return {
        mode: 'entry',
        groupId: targetRow.group.id,
        insertIndex: targetRow.group.entries.length,
        indicatorY: null,
        highlightGroupId: targetRow.group.id
      };
    }
    return {
      mode: 'entry',
      groupId: targetRow.group.id,
      insertIndex: 0,
      indicatorY: (rowIdx + 1) * ROW_HEIGHT,
      highlightGroupId: null
    };
  }

  if (targetRow.kind === 'entry') {
    const offsetInRow = contentY - rowIdx * ROW_HEIGHT;
    const after = offsetInRow >= ROW_HEIGHT / 2;
    return {
      mode: 'entry',
      groupId: targetRow.group.id,
      insertIndex: targetRow.entryIndex + (after ? 1 : 0),
      indicatorY: (rowIdx + (after ? 1 : 0)) * ROW_HEIGHT,
      highlightGroupId: null
    };
  }

  return null;
}
