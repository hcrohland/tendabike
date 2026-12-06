/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builders flexible without forcing every caller to cast. */
import { render } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Part, parts } from "../lib/part";
import { plans, ServicePlan } from "../lib/serviceplan";
import { getTypes, setCategory, types } from "../lib/types.svelte";
import { resp } from "../test/helpers";
import PlanName from "./PlanName.svelte";

describe("PlanName", () => {
  beforeEach(async () => {
    const fetchMock = vi.fn((url: string) => {
      if (url.includes("/api/types/part")) {
        return Promise.resolve(
          resp([
            {
              id: 1,
              name: "Bike",
              main: 1,
              hooks: [],
              order: 1,
              group: "gear",
              positions: [],
            },
            {
              id: 7,
              name: "brake",
              main: 1,
              hooks: [1],
              order: 2,
              group: "Brakes",
              positions: ["front", "rear"],
            },
          ]),
        );
      }
      if (url.includes("/api/types/activity")) {
        return Promise.resolve(resp([]));
      }
      return Promise.resolve(resp(null));
    });
    vi.stubGlobal("fetch", fetchMock);
    await getTypes();
    setCategory(types[1]);
    parts.setMap([]);
    plans.setMap([]);
  });

  it("names the type with slot and the gear scope for a generic plan", () => {
    const plan = new ServicePlan({
      id: "P1",
      part: null,
      what: 7,
      position: "front",
      name: "Brake Service",
      km: "1000",
    });
    plans.setMap([plan]);
    const { container } = render(PlanName, { plan });
    // "Brake Service for front brake of any bike"
    expect(container.textContent).toContain("front brake");
    expect(container.textContent).toContain("any bike");
  });

  it("names the part for a part-specific plan", () => {
    const brake = new Part({
      id: 18,
      owner: 1,
      what: 7,
      name: "Front Brake A",
      purchase: "2023-01-01T00:00:00Z",
      last_used: "2024-01-01T00:00:00Z",
      usage: "u1",
    });
    const plan = new ServicePlan({
      id: "P2",
      part: 18,
      what: 7,
      name: "Brake Service",
      km: "100",
    });
    parts.setMap([brake]);
    plans.setMap([plan]);
    const { container } = render(PlanName, { plan });
    expect(container.textContent).toContain("Front Brake A");
    // the part-specific label names no gear scope
    expect(container.textContent).not.toContain("any bike");
  });
});
