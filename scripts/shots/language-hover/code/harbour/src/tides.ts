import { readTable, type Tide } from "./table";

/** The first tide after a time, or none in the table. */
export function nextTide(tides: Tide[], after: Date): Tide | undefined {
  return tides.find((tide) => tide.at > after);
}

export async function sailBy(harbour: string, now = new Date()): Promise<string> {
  const table = await readTable(harbour);
  const high = nextTide(table, now);
  if (!high) return "No tide left today";
  const minutes = Math.round((high.at.getTime() - now.getTime()) / 60_000);
  return `High water in ${minutes} min: ${high.height.toFixed(1)} m`;
}
