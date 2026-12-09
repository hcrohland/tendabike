<script lang="ts">
  import {
    Navbar,
    NavBrand,
    NavLi,
    NavUl,
    NavHamburger,
    Dropdown,
    DropdownItem,
    DropdownDivider,
    Avatar,
    DropdownHeader,
    Spinner,
    DarkMode,
    Select,
  } from "flowbite-svelte";
  import { handleError, myfetch } from "./lib/utils";
  import { refresh, getUser } from "./lib/user.svelte";
  import { onboardingSyncUrl } from "./lib/provider.svelte";
  import {
    getOnboardingStatus,
    setOnboardingStatus,
  } from "./lib/onboarding.svelte";
  import { markHydrated, startStream, stopStream } from "./lib/stream";
  import { activities } from "./lib/activity";
  import { stateValues } from "./lib/mapable.svelte";
  import Sport from "./Widgets/Sport.svelte";
  import { getCategory } from "./lib/types.svelte";
  import { page } from "$app/state";
  import { ChevronDownOutline } from "flowbite-svelte-icons";
  import Garmin from "./Activity/Garmin.svelte";
  import ShopMenu from "./Shop/ShopMenu.svelte";
  import { getShop } from "./lib/shop.svelte";
  import * as m from "../paraglide/messages";
  import { getLocale, setLocale, locales } from "../paraglide/runtime";
  import { onDestroy } from "svelte";
  import NotificationBell from "./Widgets/NotificationBell.svelte";
  import NeutralButton from "./Widgets/NeutralButton.svelte";

  let openGarmin = $state(false);

  /// The avatar spinner tracks every reconnect snapshot and manual refresh.
  /// Initialized to a resolved promise so the avatar shows immediately on
  /// mount (the initial snapshot already completed in the layout's load()).
  let hook_promise = $state<Promise<void>>(Promise.resolve());

  /// The stream opens on mount: by the time the layout renders, the user is
  /// known (the layout's load() redirected anonymous sessions). The initial
  /// snapshot (initData) already landed, so markHydrated flushes any frames
  /// that raced it, then the stream delivers live updates.
  $effect(() => {
    markHydrated();
    if (getUser()) {
      startStream((p) => (hook_promise = p));
    }
  });

  onDestroy(() => stopStream());

  function fullrefresh() {
    hook_promise = refresh();
  }

  async function triggerHistoricSync() {
    try {
      // The route answers 204 (spec #1131): the status transition to
      // completed is the client's to record.
      await myfetch(onboardingSyncUrl, "POST");
      setOnboardingStatus("completed");
      fullrefresh();
    } catch (e) {
      handleError(e as Error);
    }
  }

  let activeUrl = $derived(page.url.pathname);

  const isDev = import.meta.env.DEV;

  if (isDev) {
    const stored = localStorage.getItem("theme");
    if (stored === "dark") {
      document.documentElement.classList.add("dark");
    }
  } else {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    document.documentElement.classList.toggle("dark", mq.matches);
    mq.addEventListener("change", (e) => {
      document.documentElement.classList.toggle("dark", e.matches);
    });
  }
</script>

<Navbar>
  <NavBrand href="/cat">
    <img
      src="/favicon.png"
      alt="TendaBike"
      title="TendaBike"
      class="rounded-circle h-11"
    />
    &nbsp; Tend a {getCategory()!.name}
  </NavBrand>
  {#if getUser()}
    <div class="flex items-center gap-4 md:order-2">
      {#if (getOnboardingStatus() === "pending" || getOnboardingStatus() === "initial_sync_postponed") && stateValues(activities).length === 0}
        <button
          class="text-white bg-blue-700 hover:bg-blue-800 focus:ring-4 focus:ring-blue-300 font-medium rounded-lg text-sm px-4 py-2"
          onclick={triggerHistoricSync}
          type="button"
        >
          {m.header_import_activities()}
        </button>
      {/if}
      <NotificationBell />
      <div id="user">
        {#await hook_promise}
          <Spinner size="10" />
        {:then}
          <Avatar src={getUser()?.avatar} class="border-2" />
        {:catch error}
          {handleError(error)}
        {/await}
      </div>

      <Dropdown simple triggeredBy="#user">
        <DropdownHeader>
          {getUser()?.firstname}
          {getUser()?.name}
        </DropdownHeader>
        <DropdownDivider />
        <Sport />
        <DropdownItem class="cursor-pointer flex-end">
          {m.header_sync()}
          <ChevronDownOutline class="inline" />
        </DropdownItem>
        <Dropdown simple>
          <DropdownItem onclick={fullrefresh}>
            {m.header_refresh()}
          </DropdownItem>
          <DropdownItem onclick={() => (openGarmin = true)}>
            {m.header_csv()}
          </DropdownItem>
          {#if getOnboardingStatus() === "initial_sync_postponed"}
            <DropdownDivider />
            <DropdownItem onclick={triggerHistoricSync}>
              {m.header_import_historic()}
            </DropdownItem>
          {/if}
        </Dropdown>
        <Garmin bind:open={openGarmin} />
        <ShopMenu />
        {#if getUser()?.is_admin}
          <DropdownDivider />
          <DropdownItem href="/admin">{m.header_admin()}</DropdownItem>
        {/if}
        <DropdownDivider />
        <DropdownItem href="/api/user/export" download="tendabike.json">
          {m.header_export()}
        </DropdownItem>
        <DropdownItem href="/about">{m.header_help()}</DropdownItem>
        <DropdownItem href="/logout">{m.header_logout()}</DropdownItem>
        <DropdownItem>
          <!-- Language switcher -->
          <Select
            value={getLocale()}
            onchange={(e) => setLocale(e.currentTarget.value as any)}
            placeholder=""
          >
            {#each locales as lang}
              <option value={lang}>{lang.toUpperCase()}</option>
            {/each}
          </Select>
        </DropdownItem>
        {#if isDev}
          <DropdownItem>
            <DarkMode />
          </DropdownItem>
        {/if}
      </Dropdown>

      <NavHamburger />
    </div>
    <NavUl
      class="max-w-full"
      {activeUrl}
      classes={{
        active: "tb-text-strong! font-semibold",
        nonActive:
          "text-tb-600 dark:text-tb-300 hover:tb-text-strong dark:hover:tb-text-strong",
      }}
    >
      <NavLi class="justify-start" href="/cat">
        {getCategory()!.localizedName()}s
      </NavLi>
      <NavLi href="/plans">{m.nav_services()}</NavLi>
      <NavLi href="/spares">{m.nav_parts()}</NavLi>
      {#if !getShop()}
        <NavLi href="/activities">{m.nav_activities()}</NavLi>
        <NavLi href="/stats">{m.nav_statistics()}</NavLi>
      {/if}
    </NavUl>
  {:else}
    <!-- The connect cards are the /about landing content for anonymous
         visitors: on /about the button would just point at the cards that are
         already there, so it only shows elsewhere. -->
    <div class="flex items-center md:order-2">
      {#if activeUrl !== "/about"}
        <NeutralButton href="/about#connect">
          {m.header_connect()}
        </NeutralButton>
      {/if}
    </div>
  {/if}
</Navbar>
