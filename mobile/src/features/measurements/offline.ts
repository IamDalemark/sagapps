import type { Carrier } from "./capture";

type Evidence = {
  cell: string;
  carrier: Carrier;
  routeToken: string;
  atMs: number;
  revision: number;
};

export class OfflineTracker {
  private readonly observations = new Map<string, Evidence>();

  reset(scope: string) {
    this.observations.delete(scope);
  }

  observe(scope: string, evidence: Evidence): number | null {
    const previous = this.observations.get(scope);
    const elapsed = previous ? evidence.atMs - previous.atMs : -1;
    if (!previous || previous.cell !== evidence.cell || previous.carrier !== evidence.carrier ||
        previous.routeToken !== evidence.routeToken || previous.revision !== evidence.revision || elapsed < 0 || elapsed > 48 * 3600_000) {
      this.observations.set(scope, evidence);
      return null;
    }
    if (elapsed < 30_000) return null;
    this.reset(scope);
    return Math.floor(elapsed / 1000);
  }
}
