<script lang="ts">
  import { live } from "./live.svelte";
  import { layout } from "./layout.svelte";
  import { onPhone } from "./platform";
  import NotesEditor from "./NotesEditor.svelte";
  import NotesSplit from "./NotesSplit.svelte";
  import TranscriptView from "./TranscriptView.svelte";

  let {
    onopen,
    onback,
  }: {
    /** Opens a Meeting in the Meetings view. */
    onopen?: (meetingId: string) => void;
    /** Shows the Meetings list. */
    onback?: () => void;
  } = $props();

  const title = $derived(live.meeting?.title ?? "No Meeting yet");

  /** The level meter's range in dBFS: empty at the floor and below, full at the ceiling and above. The phone's
   * voice-recognition input is quiet, so speech across a table stays far below 0 dBFS. */
  const METER_FLOOR = -75;
  const METER_CEILING = -15;
  const levelFill = $derived(
    live.level === null ? 0 : Math.min(1, Math.max(0, (live.level - METER_FLOOR) / (METER_CEILING - METER_FLOOR))),
  );

  function renameOnEnter(event: KeyboardEvent) {
    if (event.key === "Enter") (event.currentTarget as HTMLInputElement).blur();
  }
</script>

<section class="live" class:phone={layout.phone}>
  <header>
    <button class="back" onclick={() => onback?.()} aria-label="Back to Meetings" title="Back to Meetings">
      <svg width="18" height="18" viewBox="0 0 16 16" aria-hidden="true">
        <path d="M10 3L5 8l5 5" stroke="currentColor" stroke-width="1.6" fill="none" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
    </button>
    {#if live.recording}<span class="chip rec">{live.capture.paused ? "Paused" : "Recording"}</span>{/if}
    <h2 class:in-notes={live.meeting !== null} class:phone={onPhone && live.meeting !== null}>{title}</h2>
    {#if live.recording}
      <button class="primary" onclick={() => live.stop()} disabled={live.busy}>
        <span class="icon stop" aria-hidden="true"></span>Stop<span class="long">&nbsp;&amp; summarize</span>
      </button>
    {:else}
      <button class="record" onclick={() => live.start()} disabled={live.busy}>
        <span class="icon start" aria-hidden="true"></span>Start recording
      </button>
    {/if}
  </header>

  {#if onPhone && live.meeting}
    <div class="phone-status">
      <label class="rename">
        <span class="visually-hidden">Meeting title</span>
        <input
          value={live.meeting.title}
          aria-label="Meeting title"
          enterkeyhint="done"
          autocomplete="off"
          onchange={(e) => live.rename(e.currentTarget.value)}
          onkeydown={renameOnEnter}
        />
      </label>
      {#if live.recording}
        <div class="gauges">
          <span class="meter" role="meter" aria-label="Input level" aria-valuemin={METER_FLOOR} aria-valuemax={METER_CEILING} aria-valuenow={Math.min(METER_CEILING, Math.max(METER_FLOOR, live.level ?? METER_FLOOR))}>
            <span class="fill" style:width="{levelFill * 100}%"></span>
          </span>
          <span class="waiting">{live.waiting === 1 ? "1 Chunk waiting" : `${live.waiting} Chunks waiting`}</span>
        </div>
      {/if}
    </div>
  {/if}

  {#if onPhone && !live.recording && live.permissionReason && !live.microphoneDenied}
    <p class="reason">{live.permissionReason}</p>
  {/if}

  {#if onPhone && (live.recording ? live.capture.paused || live.capture.lowStorage : live.microphoneDenied || live.askBattery)}
    <div class="callouts">
      {#if live.recording && live.capture.paused}
        <div class="callout warn" role="status">
          Recording paused: another app has the microphone, perhaps a call. Tiro carries on when it's free.
        </div>
      {/if}
      {#if live.recording && live.capture.lowStorage}
        <div class="callout warn" role="alert">{live.capture.lowStorage}</div>
      {/if}
      {#if !live.recording && live.microphoneDenied}
        <div class="callout problem" role="alert">
          <span>Tiro can't record without the microphone, and it isn't allowed. Allow it under Permissions in Android Settings.</span>
          <button class="link" onclick={() => live.openAppSettings()}>Open Android Settings</button>
        </div>
      {/if}
      {#if !live.recording && live.askBattery}
        <div class="callout">
          <span>Nothing OS may stop a long Meeting to save battery. Let Tiro run without battery optimisation so it doesn't.</span>
          <span class="actions">
            <button class="link" onclick={() => live.requestBatteryExemption()}>Allow</button>
            <button class="link" onclick={() => live.batteryNotNow()}>Not now</button>
          </span>
        </div>
      {/if}
    </div>
  {/if}

  {#if live.error || (live.recording && (live.screenshotsProblem || live.inputNotice)) || live.notice}
    <div class="callouts">
      {#if live.error}
        <div class="callout problem" role="alert">
          <span>{live.error}</span>
          <button class="link" onclick={() => (live.error = null)}>Dismiss</button>
        </div>
      {/if}
      {#if live.recording && live.screenshotsProblem}
        <div class="callout warn">{live.screenshotsProblem}</div>
      {/if}
      {#if live.recording && live.inputNotice}
        <div class="callout warn" role="status">{live.inputNotice}</div>
      {/if}
      {#if live.notice}
        <div class="callout" class:ok={live.summaryReady}>
          <span>{live.notice}</span>
          {#if live.summaryReady && live.meeting}
            {@const id = live.meeting.id}
            <button class="link" onclick={() => onopen?.(id)}>Open the Summary</button>
          {/if}
        </div>
      {/if}
    </div>
  {/if}

  <NotesSplit notes={live.meeting ? notes : undefined}>
    {#snippet main()}
      <aside aria-labelledby="live-transcript">
        <h3 id="live-transcript">Live Transcript</h3>
        <TranscriptView
          segments={live.segments}
          follow
          stacked
          pending={live.recording ? "Transcribing the next chunk…" : undefined}
        />
      </aside>
    {/snippet}
  </NotesSplit>
  {#snippet notes()}
    {#if live.meeting}<NotesEditor meetingId={live.meeting.id} {title} />{/if}
  {/snippet}
</section>

<style>
  .live {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.57rem 1.14rem;
    padding: 1rem 1.71rem;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }
  .back {
    flex: none;
    width: 3.14rem;
    height: 3.14rem;
    padding: 0;
    border: none;
    border-radius: 10px;
    background: none;
    color: var(--fg-2);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .chip.rec {
    height: 2.57rem;
    padding: 0 1rem;
    gap: 0.71rem;
    font-size: 1rem;
  }
  .chip.rec::before {
    width: 0.71rem;
    height: 0.71rem;
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--rec-dot) 22%, transparent);
  }
  h2 {
    flex: 1 1 0;
    min-width: 0;
    margin: 0;
    font-family: inherit;
    font-size: 1rem;
    font-weight: 500;
    color: var(--fg-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  header button.primary,
  header button.record {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 0.57rem;
    height: 2.86rem;
    padding: 0 1.29rem;
    white-space: nowrap;
  }
  .icon {
    flex: none;
    width: 0.71rem;
    height: 0.71rem;
    background: currentColor;
  }
  .icon.stop {
    border-radius: 2px;
  }
  .icon.start {
    border-radius: 50%;
  }
  .phone-status {
    display: flex;
    flex-direction: column;
    gap: 0.57rem;
    padding: 0.57rem 1rem;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }
  .rename input {
    width: 100%;
    box-sizing: border-box;
  }
  .gauges {
    display: flex;
    align-items: center;
    gap: 0.86rem;
  }
  .meter {
    flex: 1;
    height: 0.57rem;
    border-radius: 999px;
    background: var(--border);
    overflow: hidden;
  }
  .meter .fill {
    display: block;
    height: 100%;
    background: var(--rec-dot);
    transition: width 0.15s linear;
  }
  .waiting {
    flex: none;
    font-size: 0.86rem;
    color: var(--fg-2);
    font-variant-numeric: tabular-nums;
  }
  .reason {
    margin: 0;
    padding: 0.57rem 1rem;
    border-bottom: 1px solid var(--border);
    font-size: 0.86rem;
    color: var(--fg-2);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  /* The title field below the header names the Meeting on the phone. */
  h2.phone {
    display: none;
  }
  .callouts {
    display: flex;
    flex-direction: column;
    gap: 0.57rem;
    padding: 0.86rem 1.71rem;
    border-bottom: 1px solid var(--border);
  }
  .callout {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
  }
  .callout .link,
  .callout .link:hover:not(:disabled) {
    flex: none;
    color: inherit;
    font-weight: 600;
    text-decoration: underline;
  }
  .callout .actions {
    flex: none;
    display: flex;
    gap: 1rem;
  }
  aside {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--aside-bg);
  }
  h3 {
    flex: none;
    margin: 0;
    padding: 1.29rem 1.43rem;
    border-bottom: 1px solid var(--border);
    font-size: 1rem;
    font-weight: 600;
  }
  @media (max-width: 600px) {
    header {
      padding: 0.57rem 1rem;
    }
    .callouts {
      padding: 0.57rem 1rem;
    }
    /* The Notes pane shows it. */
    h2.in-notes {
      visibility: hidden;
    }
  }
  /* In the phone layout, "Stop" alone keeps the button on the header's one row beside the Recording chip. */
  .phone .long {
    display: none;
  }
  /* Leave the Transcript and Notes room in a short window. */
  @media (max-height: 560px) {
    .callouts {
      max-height: 30vh;
      overflow-y: auto;
    }
  }
</style>
