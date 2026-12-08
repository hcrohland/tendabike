import { fireEvent, render, screen } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { setUser } from "../lib/user.svelte";
import { setOnboardingStatus } from "../lib/onboarding.svelte";
import { parts, Part } from "../lib/part";
import { resp } from "../test/helpers";
import InitialSyncDialog from "./InitialSyncDialog.svelte";

describe("InitialSyncDialog", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  function pendingUser(provider: "strava" | "icu") {
    return {
      id: 1,
      firstname: "Max",
      name: "Mustermann",
      avatar: undefined,
      is_admin: false,
      provider,
    };
  }

  /// Seed the dialog's world: the user, the gate's source (the status
  /// store, spec #1131 — the status lives in the provider layer, not the
  /// user record), and the gear the import will discover (the chips
  /// derive from the parts state; the gear op answers 204 and the
  /// imported parts arrive by frame, so the test seeds them directly).
  function seed(provider: "strava" | "icu", gear: string[] = []) {
    setUser(pendingUser(provider));
    setOnboardingStatus("pending");
    parts.setMap(
      gear.map(
        (name, i) =>
          new Part({
            id: 100 + i,
            owner: 1,
            // 1 = bike (mountain-bike flaticon), 301 = shoe (run flaticon).
            what: i === 0 ? 1 : 301,
            name,
          }),
      ),
    );
  }

  beforeEach(() => {
    parts.setMap([]);
    fetchMock = vi.fn().mockImplementation((url: string) => {
      // All three onboarding routes answer 204 (spec #1131): no response
      // body — the chips arrive by frame (seeded above), and the status
      // transitions are the client's to record.
      if (
        url.includes("/onboarding/gear") ||
        url.includes("/onboarding/sync") ||
        url.includes("/onboarding/postpone")
      ) {
        return Promise.resolve(resp(null, 204, true, "No Content"));
      }
      return Promise.resolve(resp(null));
    });
    vi.stubGlobal("fetch", fetchMock);
  });

  it("opens branded for a pending Strava rider, with the skip option", async () => {
    seed("strava");
    render(InitialSyncDialog);
    expect(await screen.findByText("Import from Strava")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Skip for Now" })).toBeTruthy();
  });

  it("opens branded for a pending intervals.icu rider, with the skip option", async () => {
    seed("icu");
    render(InitialSyncDialog);
    expect(await screen.findByText("Import from intervals.icu")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Skip for Now" })).toBeTruthy();
  });

  it("stays closed once the status is completed", async () => {
    setUser(pendingUser("strava"));
    setOnboardingStatus("completed");
    render(InitialSyncDialog);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("imports the gear on open (Strava)", async () => {
    seed("strava");
    render(InitialSyncDialog);
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/onboarding/gear",
        expect.objectContaining({ method: "POST" }),
      );
    });
  });

  it("imports the gear on open (icu)", async () => {
    seed("icu");
    render(InitialSyncDialog);
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/onboarding/gear",
        expect.objectContaining({ method: "POST" }),
      );
    });
  });

  it("renders the parts state as gear chips", async () => {
    seed("strava", ["Canyon Aeroad", "Shimano S-Phyre RC2"]);
    render(InitialSyncDialog);
    expect(await screen.findByText("Canyon Aeroad")).toBeTruthy();
    expect(screen.getByText("Shimano S-Phyre RC2")).toBeTruthy();
  });

  it("triggers the activity sync on Import Activities", async () => {
    seed("strava", ["Canyon Aeroad"]);
    render(InitialSyncDialog);
    await screen.findByText("Canyon Aeroad");
    fireEvent.click(
      await screen.findByRole("button", { name: "Import Activities" }),
    );
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/onboarding/sync",
        expect.objectContaining({ method: "POST" }),
      );
    });
    // The dialog closes once the sync's 204 lands.
    await vi.waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
  });

  it("postpones on Skip for now", async () => {
    seed("strava");
    render(InitialSyncDialog);
    fireEvent.click(screen.getByRole("button", { name: "Skip for Now" }));
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/onboarding/postpone",
        expect.objectContaining({ method: "POST" }),
      );
    });
  });

  it("postpones on Skip for now (icu)", async () => {
    seed("icu");
    render(InitialSyncDialog);
    fireEvent.click(screen.getByRole("button", { name: "Skip for Now" }));
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/onboarding/postpone",
        expect.objectContaining({ method: "POST" }),
      );
    });
  });

  async function testEscPostpones(provider: "strava" | "icu") {
    seed(provider);
    render(InitialSyncDialog);
    // Wait for the gear import (Step 1) to land so the dialog is idle
    // (a cancel while loading is swallowed).
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/onboarding/gear",
        expect.objectContaining({ method: "POST" }),
      );
      expect(
        screen
          .getByRole("button", { name: "Skip for Now" })
          .hasAttribute("disabled"),
      ).toBe(false);
    });
    const dialog = screen.getByRole("dialog");
    // ESC on a modal dialog: the browser fires `cancel` on the dialog
    // element — the boundary the dialog hooks (spec #974).
    dialog.dispatchEvent(
      new Event("cancel", { bubbles: true, cancelable: true }),
    );
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledWith(
        "/api/onboarding/postpone",
        expect.objectContaining({ method: "POST" }),
      );
    });
    // The dialog closes once the postponement lands.
    await vi.waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
  }

  it("postpones and closes on ESC (strava)", async () => {
    await testEscPostpones("strava");
  });

  it("postpones and closes on ESC (icu)", async () => {
    await testEscPostpones("icu");
  });

  it("renders each gear chip with its type icon", async () => {
    seed("strava", ["Canyon Aeroad", "Shimano S-Phyre RC2"]);
    render(InitialSyncDialog);
    const bikeChip = (await screen.findByText("Canyon Aeroad")).closest("span");
    expect(bikeChip?.querySelector("i")?.className).toBe(
      "flaticon-mountain-bike",
    );
    const shoeChip = screen.getByText("Shimano S-Phyre RC2").closest("span");
    expect(shoeChip?.querySelector("i")?.className).toBe("flaticon-run");
  });

  it("renders the dialog body on the primary surface and gear chips on the secondary surface", async () => {
    seed("strava", ["Canyon Aeroad"]);
    render(InitialSyncDialog);
    const chip = await screen.findByText("Canyon Aeroad");
    // the gear chip is a secondary (darker) surface…
    expect(chip.closest(".tb-surface-secondary")).toBeTruthy();
    // …sitting in the primary (light) dialog body
    const body = chip.closest(".tb-surface-primary");
    expect(body).toBeTruthy();
    expect(body?.classList.contains("tb-surface-secondary")).toBe(false);
  });
});
