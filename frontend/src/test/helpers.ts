/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding many typed contexts (class
 * constructors, state maps). `any` keeps the builders flexible without
 * forcing every caller to cast. */
import { expect, vi } from "vitest";
import { Activity } from "../lib/activity";
import { Attachment } from "../lib/attachment";
import { clearToasts } from "../lib/notification.svelte";
import { Part } from "../lib/part";
import { setShop } from "../lib/shop.svelte";
import { Usage } from "../lib/usage";
import { maxDate } from "../lib/utils";
import { type Color } from "../Widgets/color";

export function resp(body: any, status = 200, ok = true, statusText = "") {
  return {
    ok,
    status,
    statusText,
    json: async () => body,
    text: async () => (typeof body === "string" ? body : JSON.stringify(body)),
  } as unknown as Response;
}

/// The fetch-seam suites' shared fresh-session setup: no active shop, no
/// toasts, and a fresh fetch mock stubbed as the global (returned for the
/// suite to program per test). Suites add their own state resets (their
/// collection maps) around this.
export function stubFetch(): ReturnType<typeof vi.fn> {
  setShop(undefined);
  clearToasts();
  const fetchMock = vi.fn();
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

export function usage(id: string, o: Partial<any> = {}): Usage {
  return new Usage({
    id,
    count: 0,
    climb: 0,
    descend: 0,
    distance: 0,
    time: 0,
    duration: 0,
    energy: 0,
    ...o,
  });
}

/// The common Part seed data; callers extend it (a spare-type part adds
/// vendor/model).
export function partData(overrides: Partial<any> = {}): any {
  return {
    id: 7,
    owner: 1,
    what: 10,
    name: "Wheel",
    purchase: "2023-01-01T00:00:00Z",
    last_used: "2024-01-01T00:00:00Z",
    usage: "u1",
    ...overrides,
  };
}

/// The standard Attachment fixture: a part at the single slot of its gear,
/// still attached. Callers extend it (a sided part overrides position and
/// what).
export function att(overrides: Partial<any> = {}): Attachment {
  return new Attachment({
    part_id: 1,
    attached: "2023-01-01T00:00:00Z",
    gear: 100,
    position: "single",
    detached: maxDate.getTime(),
    what: 10,
    name: "part",
    usage: "u1",
    ...overrides,
  });
}

/// The standard `u1` usage seed: one ride's worth (one ride, 1000 m, an hour,
/// 100 kJ).
export function standardUsage(overrides: Partial<any> = {}): Usage {
  return usage("u1", {
    count: 1,
    distance: 1000,
    time: 3600,
    duration: 3600,
    energy: 100,
    ...overrides,
  });
}

/// A fetch mock for the `/api/types/*` endpoints the part components load:
/// one part type ("Wheel"), no activity types.
export function typesFetch() {
  return vi.fn((url: string) => {
    if (url.includes("/api/types/part")) {
      return Promise.resolve(
        resp([
          {
            id: 10,
            name: "Wheel",
            main: 1,
            hooks: [1],
            order: 1,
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
}

/// The wire shape of a part type; callers extend it.
export function partTypeData(overrides: Partial<any> = {}): any {
  return {
    id: 10,
    name: "Wheel",
    main: 1,
    hooks: [1],
    order: 1,
    group: null,
    positions: ["front", "rear"],
    ...overrides,
  };
}

/// The attach suites' type registry: the bike gear (a gear carries no slot
/// set — it is never attached), the chain (single slot) and the light
/// (front/rear slots).
export function bikeRegistry(): any[] {
  return [
    partTypeData({
      id: 1,
      name: "Bike",
      main: 1,
      hooks: [],
      order: 1,
      positions: [],
    }),
    partTypeData({
      id: 4,
      name: "chain",
      order: 11,
      group: "Drive train",
      positions: ["single"],
    }),
    partTypeData({ id: 21, name: "light", order: 21, group: "Light" }),
  ];
}

/// The shared Activity fixture.
export function activity(): Activity {
  return new Activity({
    id: "icu:100",
    user_id: 1,
    what: 301,
    name: "Ride",
    start: "2024-05-01T08:00:00Z",
    distance: 20000,
    time: 3600,
    duration: 3600,
    climb: 100,
    descend: 80,
    energy: 50,
  });
}

/// Assert that `el` renders the given color's surface role class and not the
/// other color's.
export function expectSurface(el: Element | null | undefined, color: Color) {
  const other: Color = color === "primary" ? "secondary" : "primary";
  expect(el).toBeTruthy();
  expect(el!.classList.contains(`tb-surface-${color}`)).toBe(true);
  expect(el!.classList.contains(`tb-surface-${other}`)).toBe(false);
}

/// Assert that a chip's `value` text sits on the theme's single uniform fill:
/// its nearest `.tb-fill` ancestor is the fill (not a surface role class). The
/// fill's text color is mode-dependent and lives in the theme class, so it is
/// not asserted here.
export function expectFill(value: Element | null | undefined) {
  expect(value).toBeTruthy();
  const fill = value!.closest(".tb-fill");
  expect(fill).toBeTruthy();
  expect(fill!.classList.contains("tb-surface-primary")).toBe(false);
  expect(fill!.classList.contains("tb-surface-secondary")).toBe(false);
}

/// A stand-in for the native EventSource, which jsdom does not implement.
/// The stream module takes an injectable factory, so the suites drive the
/// lifecycle (open/message/error) directly.
export class FakeES {
  static instances: FakeES[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((e: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;
  closed = false;
  constructor(public url: string) {
    FakeES.instances.push(this);
  }
  close() {
    this.closed = true;
  }
  fireOpen() {
    this.onopen?.();
  }
  fireMessage(data: string) {
    this.onmessage?.({ data });
  }
  fireError() {
    this.onerror?.();
  }
}

/// The stream factory the suites inject: one `FakeES` per URL.
export const fakeStreamFactory = (url: string) => new FakeES(url);

/// The most recently opened stream source: the suites drive the single active
/// stream through it.
export function theStream(): FakeES {
  return FakeES.instances[FakeES.instances.length - 1];
}

/// A stream-frame notification fixture: the flattened kind shape
/// (`kind` is the tag string, `data` carries the variant's fields).
export function notif(
  id: string,
  kind: string,
  data: Record<string, unknown> = {},
  overrides: Partial<any> = {},
): any {
  return {
    id,
    recipient: 1,
    lifecycle: "persistent",
    kind,
    data,
    state: "new",
    created_at: "2026-01-01T00:00:00Z",
    ...overrides,
  };
}

/// The common shop seed data; callers extend it.
export function shopData(overrides: Partial<any> = {}): any {
  return {
    id: 10,
    owner: 1,
    name: "Velo Shop",
    description: "",
    auto_approve: false,
    created_at: "2023-01-01T00:00:00Z",
    ...overrides,
  };
}

/// The common subscription-row seed data (the wire shape of a subscription
/// with its embedded shop); callers extend it.
export function subData(overrides: Partial<any> = {}): any {
  return {
    id: 100,
    shop_id: 10,
    user_id: 1,
    status: "pending",
    created_at: "2023-01-01T00:00:00Z",
    updated_at: "2023-01-02T00:00:00Z",
    shop: shopData(),
    ...overrides,
  };
}

/// The all-empty Summary fixture: every one of the nine collections an empty
/// object, accepting per-field overrides. The wire shape is a uniform object
/// with stringified id keys and `null` for tombstones.
export function summary(overrides: Partial<any> = {}): any {
  return {
    parts: {},
    part_notes: {},
    attachments: {},
    activities: {},
    usages: {},
    services: {},
    plans: {},
    shops: {},
    users: {},
    notifications: {},
    ...overrides,
  };
}

/// The suite's content-rich Summary: one entry per populated collection.
export function summaryContent(): any {
  return summary({
    parts: {
      "1": {
        id: 1,
        owner: 1,
        what: 10,
        name: "P1",
        vendor: "",
        model: "",
        purchase: "2023-01-01T00:00:00Z",
        last_used: "2024-01-01T00:00:00Z",
        disposed_at: null,
        usage: "u1",
        shop: null,
      },
    },
    part_notes: {},
    attachments: {},
    activities: {
      "100": {
        id: 100,
        user_id: 1,
        what: 301,
        name: "Ride",
        start: "2024-05-01T08:00:00Z",
        gear: null,
        climb: 0,
        descend: 0,
        distance: 1000,
        time: 3600,
        duration: 3600,
        energy: 100,
        device_name: "",
      },
    },
    usages: {
      u1: {
        id: "u1",
        count: 1,
        climb: 0,
        descend: 0,
        distance: 1000,
        time: 3600,
        duration: 3600,
        energy: 100,
      },
    },
    services: {
      S1: {
        id: "S1",
        part_id: 1,
        time: "2023-01-01T00:00:00Z",
        redone: "2023-01-01T00:00:00Z",
        name: "Svc",
        notes: "",
        usage: "u1",
        successor: null,
        plans: [],
      },
    },
    plans: {
      PL1: {
        id: "PL1",
        part: 1,
        what: 10,
        name: "Plan",
        days: null,
        hours: null,
        km: "100",
        climb: null,
        descend: null,
        rides: null,
        kJ: null,
      },
    },
    shops: {
      "10": {
        id: 10,
        owner: 1,
        name: "Shop",
        description: "",
        auto_approve: true,
        created_at: "2023-01-01T00:00:00Z",
      },
    },
    users: {
      "1": {
        id: 1,
        firstname: "Max",
        name: "Max Mustermann",
        avatar: undefined,
      },
    },
  });
}
