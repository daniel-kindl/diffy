/** Keep only selected IDs that still exist in the same review. */
export function selectedIdsForRefresh(
  availableIds: readonly number[],
  selectedIds: readonly number[],
): number[] {
  const available = new Set(availableIds);
  return selectedIds.filter((id) => available.has(id));
}
