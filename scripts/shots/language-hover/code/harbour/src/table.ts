/** One high or low water. */
export type Tide = { at: Date; height: number; high: boolean };

const tables = new Map<string, Promise<Tide[]>>();

/** The harbour's tides for the week, in order, read once. */
export function readTable(harbour: string): Promise<Tide[]> {
  const known = tables.get(harbour) ?? fetchTable(harbour);
  tables.set(harbour, known);
  return known;
}

async function fetchTable(harbour: string): Promise<Tide[]> {
  const answer = await fetch(`https://tides.example/${harbour}`);
  return answer.json();
}
