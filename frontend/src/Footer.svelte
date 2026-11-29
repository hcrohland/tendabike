<script lang="ts">
  import * as m from "../paraglide/messages";
</script>

<footer class="border-t tb-border-faint py-4 px-6 mt-8">
  <div class="flex items-center justify-between text-sm">
    <nav class="flex gap-4 tb-text-muted">
      <a href="/about" class="hover:underline">{m.footer_about()}</a>
      <a href="/data-protection" class="hover:underline"
        >{m.footer_data_protection()}</a
      >
    </nav>
    <p class="tb-text-faint">
      © Christoph Rohland 2019-2026 -
      <a
        href="https://github.com/hcrohland/tendabike"
        target="_blank"
        rel="noopener"
        class="hover:underline">Source Code</a
      >
      · {m.footer_works_with()}
    </p>
  </div>
</footer>
