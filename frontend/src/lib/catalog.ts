/** Updates that only reword an app are counted, not listed: a list of 37 identical lines tells nobody anything. */
export function splitUpdates<T extends { changes: string[]; refused?: string | null }>(updates: T[]): { listed: T[]; reworded: number } {
  const listed = updates.filter((u) => u.refused || u.changes.join() !== "Wording or settings");
  return { listed, reworded: updates.length - listed.length };
}
