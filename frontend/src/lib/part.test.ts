/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builders flexible without forcing every caller to cast. */
import { describe, expect, it, vi, beforeEach } from "vitest";
import { Part, parts } from "./part";
import { resp, summary } from "../test/helpers";

function partData(overrides: Partial<any> = {}): any {
  return {
    id: 1,
    owner: 1,
    what: 10,
    name: "Wheel",
    vendor: "Velo",
    model: "X1",
    purchase: "2023-01-01T00:00:00Z",
    last_used: "2024-01-01T00:00:00Z",
    disposed_at: null,
    usage: "u1",
    shop: null,
    ...overrides,
  };
}

describe("Part CRUD", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    parts.setMap([]);
    fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
  });

  describe("create", () => {
    it("POSTs the part and returns a new Part instance", async () => {
      const created = partData({ id: 42 });
      fetchMock.mockResolvedValue(resp(created));
      const p = new Part(partData({ id: undefined }));
      const result = (await p.create())!;
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part");
      expect(option.method).toBe("POST");
      expect(result).toBeInstanceOf(Part);
      expect(result.id).toBe(42);
      expect(result.name).toBe("Wheel");
    });

    it("leaves the parts map to the stream frame", async () => {
      const created = partData({ id: 42 });
      fetchMock.mockResolvedValue(resp(created));
      const p = new Part(partData({ id: undefined }));
      await p.create();
      expect(parts[42]).toBeUndefined();
    });
  });

  describe("update", () => {
    it("PUTs the part to /api/part/{id}", async () => {
      const updated = partData({ id: 5, name: "New Wheel" });
      fetchMock.mockResolvedValue(resp(updated));
      const p = new Part(partData({ id: 5 }));
      p.name = "New Wheel";
      await p.update();
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/5");
      expect(option.method).toBe("PUT");
    });

    it("leaves the parts map to the stream frame", async () => {
      const updated = partData({ id: 5, name: "Changed" });
      fetchMock.mockResolvedValue(resp(updated));
      parts.setMap([partData({ id: 5, name: "Old" })]);
      const p = new Part(partData({ id: 5, name: "Old" }));
      p.name = "Changed";
      await p.update();
      expect(parts[5].name).toBe("Old");
    });
  });

  describe("delete", () => {
    it("DELETEs /api/part/{id}; the tombstone arrives via the stream", async () => {
      const existing = new Part(partData({ id: 5 }));
      parts.setMap([partData({ id: 5 })]);
      fetchMock.mockResolvedValue(resp(null, 204, true, "No Content"));
      await existing.delete();
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/5");
      expect(option.method).toBe("DELETE");
      expect(parts[5]).toBeDefined();
    });
  });

  describe("attach", () => {
    it("POSTs to /api/part/attach with event data", async () => {
      fetchMock.mockResolvedValue(resp(summary()));
      const p = new Part(partData({ id: 5 }));
      const date = new Date("2024-01-01T00:00:00Z");
      await p.attach(date, true, 1);
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/attach");
      expect(option.method).toBe("POST");
      const body = JSON.parse(option.body);
      expect(body.part_id).toBe(5);
      expect(body.all).toBe(true);
      expect(body.gear).toBe(1);
      expect(body.hook).toBeUndefined();
    });

    it("leaves the maps to the stream frame", async () => {
      const data = partData({ id: 5 });
      const sum = summary({ parts: { "5": data } });
      fetchMock.mockResolvedValue(resp(sum));
      const p = new Part(partData({ id: 5 }));
      await p.attach(new Date(), true, 1);
      expect(parts[5]).toBeUndefined();
    });

    it("POSTs the position for a positioned part", async () => {
      fetchMock.mockResolvedValue(resp(summary()));
      const p = new Part(partData({ id: 5 }));
      const date = new Date("2024-01-01T00:00:00Z");
      await p.attach(date, true, 1, "front");
      const [, option] = fetchMock.mock.calls[0];
      const body = JSON.parse(option.body);
      expect(body.position).toBe("front");
    });

    it("omits the position when none is given", async () => {
      fetchMock.mockResolvedValue(resp(summary()));
      const p = new Part(partData({ id: 5 }));
      const date = new Date("2024-01-01T00:00:00Z");
      await p.attach(date, true, 1);
      const [, option] = fetchMock.mock.calls[0];
      const body = JSON.parse(option.body);
      expect(body.position).toBeUndefined();
    });
  });

  describe("detach", () => {
    it("POSTs to /api/part/detach with event data", async () => {
      fetchMock.mockResolvedValue(resp(summary()));
      const p = new Part(partData({ id: 5 }));
      const date = new Date("2024-06-01T00:00:00Z");
      await p.detach(date, false);
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/detach");
      expect(option.method).toBe("POST");
      const body = JSON.parse(option.body);
      expect(body.part_id).toBe(5);
      expect(body.all).toBe(false);
      expect(body.gear).toBe(0);
      expect(body.hook).toBeUndefined();
    });
  });

  describe("dispose", () => {
    it("POSTs to /api/part/dispose with event data", async () => {
      fetchMock.mockResolvedValue(resp(summary()));
      const p = new Part(partData({ id: 5 }));
      const date = new Date("2024-06-01T00:00:00Z");
      await p.dispose(date, true);
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/dispose");
      expect(option.method).toBe("POST");
      const body = JSON.parse(option.body);
      expect(body.part_id).toBe(5);
      expect(body.all).toBe(true);
    });
  });

  describe("recover", () => {
    it("POSTs to /api/part/recover", async () => {
      fetchMock.mockResolvedValue(resp(summary()));
      const p = new Part(partData({ id: 5 }));
      await p.recover(true);
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/recover");
      expect(option.method).toBe("POST");
      const body = JSON.parse(option.body);
      expect(body.part_id).toBe(5);
      expect(body.all).toBe(true);
    });
  });
});
