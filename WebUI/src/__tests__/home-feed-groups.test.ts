import { describe, expect, it } from "vitest";
import type { FeedItem } from "../bridge";
import { buildFeedGroups, dayLabelFromStart, localDayStartMs } from "../homeFeed";

const item = (id: string, date: Date, kind: FeedItem["kind"] = "dictation"): FeedItem =>
  ({ id, kind, date: date.toISOString(), title: id, text: id }) as unknown as FeedItem;

// Wednesday 9 Dec 2026, 15:00 local time.
const NOW = new Date(2026, 11, 9, 15, 0);
const at = (dayOffset: number, hour: number) => new Date(2026, 11, 9 + dayOffset, hour, 0);

describe("Início grouped by day", () => {
  it("keeps one group per day when items arrive out of order", () => {
    // Today, yesterday, then today and yesterday again: the order that used to
    // produce two "Hoje" groups with the same React key.
    const items = [item("a", at(0, 10)), item("b", at(-1, 9)), item("c", at(0, 14)), item("d", at(-1, 18))];
    const groups = buildFeedGroups({ items, nowMs: NOW.getTime(), groupHomeMeetings: false });
    expect(groups.map((g) => g.label)).toEqual(["Hoje", "Ontem"]);
    expect(new Set(groups.map((g) => g.key)).size).toBe(groups.length);
    expect(groups[0].items.map((i) => i.id)).toEqual(["c", "a"]);
    expect(groups[1].items.map((i) => i.id)).toEqual(["d", "b"]);
  });

  it("skips items with an unreadable date instead of grouping them under a bad day", () => {
    const bad = { ...item("x", NOW), date: "não é data" } as FeedItem;
    const groups = buildFeedGroups({ items: [bad, item("a", at(0, 9))], nowMs: NOW.getTime(), groupHomeMeetings: false });
    expect(groups).toHaveLength(1);
    expect(groups[0].items.map((i) => i.id)).toEqual(["a"]);
  });

  it("labels days in pt-BR, capitalised, and never names a weekday for a future day", () => {
    const today = localDayStartMs(NOW);
    expect(dayLabelFromStart(today, today)).toBe("Hoje");
    expect(dayLabelFromStart(localDayStartMs(at(-1, 0)), today)).toBe("Ontem");
    expect(dayLabelFromStart(localDayStartMs(at(-3, 0)), today)).toBe("Domingo");
    const tomorrow = dayLabelFromStart(localDayStartMs(at(1, 0)), today);
    expect(tomorrow).toMatch(/10/);
    expect(tomorrow).toMatch(/dez/i);
  });
});
