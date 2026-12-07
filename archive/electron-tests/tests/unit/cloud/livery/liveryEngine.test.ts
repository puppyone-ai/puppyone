import { describe, expect, it } from "vitest";
import {
  LIVERY_FAMILIES,
  formatLiverySerial,
  memberAvatarColor,
  memberAvatarInitial,
  rerollLiverySeed,
  resolveLiveryAccent,
  resolveSpaceLivery,
} from "../../../../src/features/cloud/livery";

describe("liveryEngine", () => {
  it("resolves deterministic default livery for any Space ID (personal or team)", () => {
    const first = resolveSpaceLivery({ id: "space-personal-1" });
    const second = resolveSpaceLivery({ id: "space-personal-1" });
    const other = resolveSpaceLivery({ id: "space-acme-studio" });

    expect(first).toEqual(second);
    expect(LIVERY_FAMILIES).toContain(first.family);
    expect(first.seed).toBeGreaterThanOrEqual(0);
    expect(first.seed).toBeLessThan(10_000);
    expect(other.seed).not.toBe(first.seed);
  });

  it("honors explicit Space livery family and seed overrides", () => {
    const custom = resolveSpaceLivery({
      id: "space-acme",
      liveryFamily: "stars",
      liverySeed: 445,
    });
    expect(custom).toEqual({ family: "stars", seed: 445 });
    expect(formatLiverySerial(custom.seed)).toBe("No.0445");
  });

  it("rerolls into a new valid seed in 0..9999", () => {
    const next = rerollLiverySeed(445);
    expect(next).not.toBe(445);
    expect(next).toBeGreaterThanOrEqual(0);
    expect(next).toBeLessThan(10_000);
  });

  it("produces a valid hex accent color for every livery family", () => {
    for (const family of LIVERY_FAMILIES) {
      expect(resolveLiveryAccent(family, 1706)).toMatch(/^#[0-9a-fA-F]{6}$/);
    }
  });

  it("produces deterministic member avatar colors and initials", () => {
    expect(memberAvatarColor("u-lina")).toBe(memberAvatarColor("u-lina"));
    expect(memberAvatarColor("u-lina")).toMatch(/^#[0-9a-fA-F]{6}$/);
    expect(memberAvatarInitial("Lina Chen", "lina@acme.test")).toBe("L");
    expect(memberAvatarInitial(null, "tom@acme.test")).toBe("T");
  });
});
