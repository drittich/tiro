<script lang="ts">
  /** The phone's Search tab: Search and Ask, one at a time, under this switch. */
  let { current, onswitch }: { current: "search" | "ask"; onswitch?: () => void } = $props();
</script>

<div class="segmented switch" role="tablist" aria-label="Search or Ask">
  <button role="tab" aria-selected={current === "search"} onclick={() => current !== "search" && onswitch?.()}>Search</button>
  <button role="tab" aria-selected={current === "ask"} onclick={() => current !== "ask" && onswitch?.()}>Ask</button>
</div>

<style>
  .switch {
    display: grid;
    grid-template-columns: 1fr 1fr;
  }
  .switch > button {
    height: 2.86rem;
  }
</style>
