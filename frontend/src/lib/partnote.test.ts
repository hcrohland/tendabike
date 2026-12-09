/* eslint-disable @typescript-eslint/no-explicit-any -- Test fixtures are
 * deliberately loose wire-shape objects feeding the class constructors.
 * `any` keeps the builder flexible without forcing every caller to cast. */
import { describe, expect, it, vi, beforeEach } from "vitest";
import {
  PartNote,
  partNotes,
  notes_for_part,
  createTextNote,
  createFileNote,
  fmtSize,
} from "./partnote";
import { Shop, setShop } from "./shop.svelte";
import { clearToasts } from "./notification.svelte";
import { resp } from "../test/helpers";

/// The common note seed data; callers extend it.
function noteData(overrides: Partial<any> = {}): any {
  return {
    id: 11,
    part: 7,
    name: "Receipt",
    mime: null,
    filename: null,
    size: null,
    created: "2024-01-01T00:00:00Z",
    ...overrides,
  };
}

describe("PartNote writes", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    partNotes.setMap([]);
    setShop(undefined);
    clearToasts();
    fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
  });

  describe("updateName", () => {
    it("PUTs the name to /api/part/notes/{id} and resolves null on 204", async () => {
      fetchMock.mockResolvedValue(resp(null, 204, true, ""));
      const note = new PartNote(noteData());
      const res = await note.updateName("New name");
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/notes/11");
      expect(option.method).toBe("PUT");
      expect(JSON.parse(option.body)).toEqual({ name: "New name" });
      // The change rides the stream frame: the write itself answers 204.
      expect(res).toBeNull();
    });
  });

  describe("updateFile (multipart)", () => {
    it("PUTs a FormData body to /api/part/notes/{id}/file through the seam", async () => {
      fetchMock.mockResolvedValue(resp(null, 204, true, ""));
      const note = new PartNote(noteData());
      const file = new File(["pdf-bytes"], "receipt.pdf", {
        type: "application/pdf",
      });
      const res = await note.updateFile("Receipt", file);
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/notes/11/file");
      expect(option.method).toBe("PUT");
      expect(option.credentials).toBe("include");
      const body = option.body as FormData;
      expect(body).toBeInstanceOf(FormData);
      expect(body.get("name")).toBe("Receipt");
      expect((body.get("file") as File).name).toBe("receipt.pdf");
      // No forced JSON content type: the browser sets the multipart
      // boundary with its own delimiter.
      expect(option.headers["Content-Type"]).toBeUndefined();
      expect(res).toBeNull();
    });

    it("carries the active shop's header on the multipart request", async () => {
      fetchMock.mockResolvedValue(resp(null, 204, true, ""));
      setShop(new Shop({ id: 10 }));
      const note = new PartNote(noteData());
      await note.updateFile("Receipt", new File(["x"], "r.pdf"));
      const [, option] = fetchMock.mock.calls[0];
      expect(option.headers).toEqual({ "X-Active-Shop": "10" });
    });
  });

  describe("removeFile", () => {
    it("DELETEs /api/part/notes/{id}/file", async () => {
      fetchMock.mockResolvedValue(resp(null, 204, true, ""));
      const note = new PartNote(noteData());
      await note.removeFile();
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/notes/11/file");
      expect(option.method).toBe("DELETE");
    });
  });

  describe("delete", () => {
    it("DELETEs /api/part/notes/{id}; the tombstone arrives via the stream", async () => {
      partNotes.setMap([noteData()]);
      fetchMock.mockResolvedValue(resp(null, 204, true, ""));
      const note = new PartNote(noteData());
      await note.delete();
      const [url, option] = fetchMock.mock.calls[0];
      expect(url).toBe("/api/part/notes/11");
      expect(option.method).toBe("DELETE");
      expect(partNotes[11]).toBeDefined();
    });
  });
});

describe("createTextNote", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    partNotes.setMap([]);
    setShop(undefined);
    clearToasts();
    fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
  });

  it("POSTs the name to /api/part/{part}/notes and leaves the map to the stream", async () => {
    fetchMock.mockResolvedValue(resp(noteData({ id: 12 })));
    await createTextNote(7, "Receipt");
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part/7/notes");
    expect(option.method).toBe("POST");
    expect(JSON.parse(option.body)).toEqual({ name: "Receipt" });
    expect(partNotes[12]).toBeUndefined();
  });
});

describe("createFileNote (multipart)", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    partNotes.setMap([]);
    setShop(undefined);
    clearToasts();
    fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
  });

  it("POSTs a FormData body to /api/part/{part}/notes/file through the seam", async () => {
    fetchMock.mockResolvedValue(resp(null, 201, true, "Created"));
    const file = new File(["img-bytes"], "photo.png", { type: "image/png" });
    await createFileNote(7, "Photo", file);
    const [url, option] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/part/7/notes/file");
    expect(option.method).toBe("POST");
    expect(option.credentials).toBe("include");
    const body = option.body as FormData;
    expect(body).toBeInstanceOf(FormData);
    expect(body.get("name")).toBe("Photo");
    expect((body.get("file") as File).name).toBe("photo.png");
    expect(option.headers["Content-Type"]).toBeUndefined();
  });

  it("carries the active shop's header on the multipart request", async () => {
    fetchMock.mockResolvedValue(resp(null, 201, true, "Created"));
    setShop(new Shop({ id: 10 }));
    await createFileNote(7, "Photo", new File(["x"], "p.png"));
    const [, option] = fetchMock.mock.calls[0];
    expect(option.headers).toEqual({ "X-Active-Shop": "10" });
  });
});

describe("notes_for_part", () => {
  it("filters the collection to the part's notes", () => {
    partNotes.setMap([
      noteData({ id: 1, part: 7 }),
      noteData({ id: 2, part: 8 }),
    ]);
    expect(notes_for_part(7).map((n) => n.id)).toEqual([1]);
  });
});

describe("PartNote file predicates", () => {
  it("hasFile/hasImage follow the mime, and fileUrl keys on the id", () => {
    const plain = new PartNote(noteData({ mime: null }));
    expect(plain.hasFile()).toBe(false);
    expect(plain.hasImage()).toBeFalsy();
    expect(plain.fileUrl()).toBe("/api/part/notes/11/file");

    const image = new PartNote(noteData({ mime: "image/png" }));
    expect(image.hasFile()).toBe(true);
    expect(image.hasImage()).toBe(true);
  });
});

describe("fmtSize", () => {
  it("formats bytes, kilobytes and megabytes", () => {
    expect(fmtSize(512)).toBe("512 B");
    expect(fmtSize(2048)).toBe("2.0 KB");
    expect(fmtSize(5 * 1024 * 1024)).toBe("5.0 MB");
  });
});
