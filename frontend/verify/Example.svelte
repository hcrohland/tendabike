<script module lang="ts">
  /* eslint-disable @typescript-eslint/no-explicit-any -- The scratch fetch
   * mock stands in for the browser's fetch and takes the loose request
   * shape. */
  import { Activity, activities } from "../src/lib/activity";
  import { Part, parts } from "../src/lib/part";
  import { Service, services } from "../src/lib/service";
  import { ServicePlan, plans } from "../src/lib/serviceplan";
  import { Usage, usages } from "../src/lib/usage";
  import { Type } from "../src/lib/types.svelte";
  import { Shop, shops } from "../src/lib/shop.svelte";
  import { setUser } from "../src/lib/user.svelte";
  import { setOnboardingStatus } from "../src/lib/onboarding.svelte";
  import { deleteShop } from "../src/Shop/DeleteShop.svelte";

  // The harness has no backend: stub the app's /api/* fetches with empty
  // JSON so components that load data (shop parts, the offline banner's
  // providers) settle to a renderable state.
  const realFetch = window.fetch;
  window.fetch = (async (input: any, init?: any) => {
    if (String(input).includes("/api/")) {
      return new Response("[]", {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }
    return realFetch(input, init);
  }) as typeof fetch;

  // Seed the state objects the components read, so the harness renders real
  // Part/Service/ServicePlan components without the full stack.
  activities.setMap([
    new Activity({
      id: "a1",
      user_id: 1,
      what: 1,
      name: "Morning Ride",
      start: "2024-06-15T08:00:00Z",
      gear: 5,
      climb: 120,
      descend: 110,
      distance: 25000,
      time: 3600,
      duration: 3600,
      energy: 250,
      device_name: "Garmin",
    }),
  ]);
  parts.setMap([
    new Part({
      id: 5,
      owner: 1,
      what: 10,
      name: "Wheel",
      vendor: "Rider",
      model: "700c",
      purchase: "2023-01-01T00:00:00Z",
      last_used: "2024-01-01T00:00:00Z",
      usage: "u1",
    }),
    // A disposed spare: the spare-type selector renders it on the secondary
    // surface with the secondary chip fill (behind the show-more toggle).
    new Part({
      id: 6,
      owner: 1,
      what: 10,
      name: "Old Wheel",
      vendor: "Rider",
      model: "700c",
      purchase: "2022-01-01T00:00:00Z",
      last_used: "2023-01-01T00:00:00Z",
      usage: "u1",
      disposed_at: "2024-06-01T00:00:00Z",
    }),
  ]);
  // The spare-type selector reads its parts through the `parts` map (seeded
  // above); the type instance itself needs no module state.
  const spareType = new Type({
    id: 10,
    name: "Wheel",
    main: 1,
    hooks: [1],
    order: 1,
  });
  shops[10] = new Shop({
    id: 10,
    owner: 1,
    name: "Velo Shop",
    description: "Local shop",
    auto_approve: true,
    created_at: "2023-01-01T00:00:00Z",
  });
  // A pending icu user: the initial-sync dialog opens for them on mount —
  // the gate's source is the status store now (spec #1131).
  setUser({
    id: 1,
    firstname: "Max",
    name: "Max Mustermann",
    avatar: undefined,
    is_admin: false,
    provider: "icu",
  });
  setOnboardingStatus("pending");
  // Open the shop-delete modal so its footer buttons render.
  deleteShop(shops[10] as Shop);
  usages.setMap([
    new Usage({
      id: "u1",
      count: 10,
      climb: 100,
      descend: 80,
      distance: 50000,
      time: 10800,
      duration: 10800,
      energy: 300,
    }),
  ]);
  plans.setMap([
    new ServicePlan({
      id: "P1",
      part: 5,
      what: 10,
      name: "Wheel Service",
      km: "100",
    }),
  ]);
  services.setMap([
    new Service({
      id: "S1",
      part_id: 5,
      time: "2024-01-01T00:00:00Z",
      redone: "2023-06-01T00:00:00Z",
      name: "Annual Service",
      notes: "",
      usage: "u1",
      successor: null,
      plans: ["P1"],
    }),
    new Service({
      id: "S0",
      part_id: 5,
      time: "2023-06-01T00:00:00Z",
      redone: "2023-01-01T00:00:00Z",
      name: "Earlier Service",
      notes: "",
      usage: "u1",
      successor: "S1",
      plans: ["P1"],
    }),
  ]);
</script>

<script lang="ts">
  import Admin from "../src/Admin/Admin.svelte";
  import DeleteShopModal from "../src/Shop/DeleteShop.svelte";
  import Card from "../src/Widgets/Card.svelte";
  import Chip from "../src/Widgets/Chip.svelte";
  import InitialSyncDialog from "../src/Widgets/InitialSyncDialog.svelte";
  import PlanBlock from "../src/ServicePlan/PlanBlock.svelte";
  import ServiceHist from "../src/Service/ServiceHist.svelte";
  import ShopCard from "../src/Shop/ShopCard.svelte";
  import SpareType from "../src/Spares/SpareType.svelte";
  import AdminCard from "../src/Admin/AdminCard.svelte";
  import OfflineBanner from "../src/OfflineBanner.svelte";
  import NeutralButton from "../src/Widgets/NeutralButton.svelte";
  import ActCard from "../src/Activity/ActCard.svelte";
  import DateTime from "../src/Widgets/DateTime.svelte";
  import { Navbar, NavUl, NavLi } from "flowbite-svelte";
  import { stateValues } from "../src/lib/mapable.svelte";
  import { loadProviders } from "../src/lib/provider.svelte";
  import type { AdminRow } from "../src/lib/user.svelte";

  const shop = shops[10] as Shop;
  const users = {
    1: { id: 1, firstname: "Max", name: "Mustermann", avatar: undefined },
  };
  const adminRow: AdminRow = {
    user: {
      id: 3,
      firstname: "Max",
      name: "Mustermann",
      avatar: undefined,
      is_admin: false,
      provider: "strava",
    },
    parts: 2,
    activities: 7,
    events: 11,
    disabled: false,
    provider: "strava",
  };

  // The offline banner shows once the (stubbed) providers fetch settles
  // with an empty enabled set.
  $effect(() => {
    loadProviders();
  });
</script>

<!--
  The harness example. Renders the neutral components — the wrapper
  card/chip/fill scenarios, plus the real Part/Service/ServicePlan
  components (a plan block: secondary card + nested primary row + matching
  button; a service history card: secondary card + nested primary history
  block), the Shop/Spares/Admin/top-level call sites (a shop card, the
  spare-type selector, an admin card, the offline banner), the admin
  page-base buttons, the shop-delete modal footer, and the initial-sync
  dialog on the icu branch — with class anchors the real-browser check reads
  computed styles from.
-->
<div class="p-6 max-w-md space-y-6">
  <section data-testid="scenario-card">
    <p class="text-sm font-semibold mb-2">
      card (secondary) + uniform-fill chip
    </p>
    <Card color="secondary">
      <div class="p-2">
        <Chip value="5" label="Rides" />
      </div>
    </Card>
  </section>

  <section data-testid="scenario-nested">
    <p class="text-sm font-semibold mb-2">nested card flip</p>
    <Card color="secondary">
      <p>outer card (secondary surface)</p>
      <Card color="primary">
        <p>inner card (primary surface)</p>
      </Card>
    </Card>
  </section>

  <section data-testid="scenario-fills">
    <p class="text-sm font-semibold mb-2">
      uniform fill (identical for primary & secondary)
    </p>
    <div class="flex flex-wrap gap-2">
      <NeutralButton data-testid="fill-primary">primary</NeutralButton>
      <NeutralButton data-testid="fill-secondary">secondary</NeutralButton>
    </div>
  </section>

  <section data-testid="scenario-planblock">
    <p class="text-sm font-semibold mb-2">
      PlanBlock (secondary card, nested primary row)
    </p>
    {#each stateValues(plans) as plan (plan.id)}
      <PlanBlock {plan} />
    {/each}
  </section>

  <section data-testid="scenario-servicehist">
    <p class="text-sm font-semibold mb-2">ServiceHist (secondary card)</p>
    {#each stateValues(services) as service (service.id)}
      {#if service.successor == null}
        <ServiceHist {service} />
      {/if}
    {/each}
  </section>

  <section data-testid="scenario-shopcard">
    <p class="text-sm font-semibold mb-2">
      ShopCard (secondary card, uniform-fill chip)
    </p>
    <ShopCard {shop} {users} isOwner={true} />
  </section>

  <section data-testid="scenario-sparetype">
    <p class="text-sm font-semibold mb-2">
      SpareType (secondary block, primary part card, uniform-fill chip)
    </p>
    <SpareType type={spareType} update={() => {}} attachee={0} />
  </section>

  <section data-testid="scenario-admincard">
    <p class="text-sm font-semibold mb-2">
      AdminCard (secondary card, uniform-fill chip)
    </p>
    <AdminCard
      row={adminRow}
      refresh={() => {}}
      createSync={() => {}}
      deleteUser={() => {}}
    />
  </section>

  <section data-testid="scenario-offline">
    <p class="text-sm font-semibold mb-2">OfflineBanner (secondary surface)</p>
    <OfflineBanner />
  </section>

  <section data-testid="scenario-admin">
    <p class="text-sm font-semibold mb-2">
      admin page-base buttons (uniform fill)
    </p>
    <Admin />
  </section>

  <section data-testid="scenario-deleteshop">
    <p class="text-sm font-semibold mb-2">
      shop-delete modal footer (cancel: uniform fill)
    </p>
    <DeleteShopModal />
  </section>

  <section data-testid="scenario-icudialog">
    <p class="text-sm font-semibold mb-2">
      initial-sync dialog, icu branch (import: uniform fill)
    </p>
    <InitialSyncDialog />
  </section>

  <section data-testid="scenario-actcard">
    <p class="text-sm font-semibold mb-2">ActCard (primary surface)</p>
    {#each stateValues(activities) as act (act.id)}
      <ActCard activity={act} />
    {/each}
  </section>

  <section data-testid="scenario-btn-sizes">
    <p class="text-sm font-semibold mb-2">
      NeutralButton sm + xs (padding check)
    </p>
    <div class="flex flex-wrap gap-2">
      <NeutralButton size="sm" data-testid="btn-sm">sm</NeutralButton>
      <NeutralButton size="xs" data-testid="btn-xs">xs</NeutralButton>
    </div>
  </section>

  <section data-testid="scenario-datetime">
    <p class="text-sm font-semibold mb-2">
      DateTime (datepicker trigger at the widget's default size)
    </p>
    <DateTime />
  </section>

  <section data-testid="scenario-modifiers">
    <p class="text-sm font-semibold mb-2">
      modifier utilities (standard border, emphasized border, focus ring)
    </p>
    <div class="flex flex-col gap-2">
      <div data-testid="mod-border" class="border tb-border rounded px-2 py-1">
        tb-border
      </div>
      <div
        data-testid="mod-border-emphasized"
        class="border tb-border-emphasized rounded px-2 py-1"
      >
        tb-border-emphasized
      </div>
      <div data-testid="mod-focus-ring" class="tb-focus-ring rounded px-2 py-1">
        tb-focus-ring
      </div>
    </div>
  </section>

  <section data-testid="scenario-text-roles">
    <p class="text-sm font-semibold mb-2">
      text roles (faint, heading, body, muted) + faint border + surface
    </p>
    <div class="flex flex-col gap-2">
      <span data-testid="text-faint" class="tb-text-faint">faint text</span>
      <span data-testid="text-heading" class="tb-text-heading">
        heading text
      </span>
      <span data-testid="text-body" class="text-tb-600 dark:text-tb-300">
        body text
      </span>
      <span data-testid="text-muted" class="tb-text-muted">muted text</span>
      <div
        data-testid="surface-primary"
        class="tb-surface-primary rounded px-2 py-1"
      >
        surface-primary text
      </div>
      <div
        data-testid="border-faint"
        class="border tb-border-faint rounded px-2 py-1"
      >
        tb-border-faint
      </div>
    </div>
  </section>

  <section data-testid="scenario-hover">
    <p class="text-sm font-semibold mb-2">
      nav hover state (the exact nonActive nav classes from Header)
    </p>
    <span
      data-testid="nav-hover"
      class="inline-block cursor-pointer text-tb-600 dark:text-tb-300 hover:tb-text-strong dark:hover:tb-text-strong px-2 py-1"
    >
      nav hover
    </span>
  </section>

  <section data-testid="scenario-nav-active">
    <p class="text-sm font-semibold mb-2">
      nav active link (tb-text-strong! overrides flowbite's text-white)
    </p>
    <Navbar>
      <NavUl
        activeUrl="/plans"
        classes={{
          active: "tb-text-strong! font-semibold",
          nonActive:
            "text-tb-600 dark:text-tb-300 hover:tb-text-strong dark:hover:tb-text-strong",
        }}
      >
        <NavLi href="/plans" data-testid="nav-active-link">Services</NavLi>
        <NavLi href="/spares">Parts</NavLi>
      </NavUl>
    </Navbar>
  </section>
</div>
