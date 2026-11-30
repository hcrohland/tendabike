<!--
  Browser entry for component verification (see docs/component-verify.md).
  main.ts mounts THIS file, not Example.svelte. Example.svelte is the
  test-gated gallery (verify-harness.test.ts imports it directly), so it is
  never edited for a browser check; you overwrite Scratch.svelte instead, run
  the check, then restore this default. The default re-mounts the gallery so
  the out-of-the-box browser view is unchanged.
-->
<script lang="ts">
  import Example from "./Example.svelte";
</script>

<Example />
