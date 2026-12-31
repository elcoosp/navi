import type { Location } from "./types";

export interface HistoryEntry {
  key: string;
  location: Location;
}

export type HistoryAction = "push" | "replace" | "back" | "forward" | "go";

export interface HistoryMove {
  entries: readonly HistoryEntry[];
  index: number;
  action: HistoryAction;
}

export interface MemoryHistory {
  entries(): readonly HistoryEntry[];
  index(): number;
  current(): HistoryEntry;
  location(): Location;
  push(location: Location): HistoryEntry;
  replace(location: Location): HistoryEntry;
  back(count?: number): boolean;
  forward(count?: number): boolean;
  go(delta: number): boolean;
  subscribe(listener: (move: HistoryMove) => void): () => void;
}

export function createMemoryHistory(initial: Location): MemoryHistory {
  let items: HistoryEntry[] = [];
  let index = 0;
  let nextKey = 1;
  const listeners = new Set<(move: HistoryMove) => void>();

  const makeEntry = (location: Location): HistoryEntry => ({ key: `entry-${nextKey++}`, location });
  items.push(makeEntry(initial));

  const emit = (action: HistoryAction): void => {
    const move: HistoryMove = { entries: items.slice(), index, action };
    for (const listener of [...listeners]) listener(move);
  };

  const moveBy = (delta: number, action: HistoryAction): boolean => {
    const next = Math.min(items.length - 1, Math.max(0, index + delta));
    if (next === index) return false;
    index = next;
    emit(action);
    return true;
  };

  return {
    entries: () => items,
    index: () => index,
    current: () => items[index]!,
    location: () => items[index]!.location,
    push(location: Location): HistoryEntry {
      const entry = makeEntry(location);
      items = items.slice(0, index + 1);
      items.push(entry);
      index = items.length - 1;
      emit("push");
      return entry;
    },
    replace(location: Location): HistoryEntry {
      const entry = makeEntry(location);
      items[index] = entry;
      emit("replace");
      return entry;
    },
    back(count = 1): boolean {
      return moveBy(-Math.abs(count), "back");
    },
    forward(count = 1): boolean {
      return moveBy(Math.abs(count), "forward");
    },
    go(delta: number): boolean {
      if (delta === 0) return false;
      return moveBy(delta, delta < 0 ? "back" : "forward");
    },
    subscribe(listener: (move: HistoryMove) => void): () => void {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
