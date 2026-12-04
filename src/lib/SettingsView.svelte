<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { ask } from "@tauri-apps/plugin-dialog";
  import {
    api,
    EVENTS,
    formatGb,
    formatMemory,
    formatUsd,
    type InputDevice,
    type LocalModelId,
    type LocalModelView,
    type LocalStatus,
    type Microphone,
    type SettingsView,
    type SpendSummary,
    type Theme,
    type Transcription,
    type UpdateStatus,
  } from "./api";
  import { applyAppearance, BUNDLED_FONTS } from "./appearance";
  import { phoneMicChoices } from "./phoneMic";

  // ZDR-eligible models from the spike (issue 01). Any OpenRouter transcription model ID can be typed in.
  const KNOWN_MODELS = ["elevenlabs/scribe-v2", "openai/whisper-large-v3-turbo", "deepgram/nova-3", "assemblyai/universal-3-6-pro"];

  const LOCAL_MODELS: Record<LocalModelId, string> = {
    "large-v3-turbo": "Fast, and nearly as accurate. The default.",
    "large-v3": "More accurate, but slower and about twice the size.",
  };

  let view = $state<SettingsView | null>(null);
  let transcription = $state<Transcription>("cloud");
  let sttModel = $state("");
  let localModel = $state<LocalModelId>("large-v3-turbo");
  let local = $state<LocalStatus | null>(null);
  let localProblem = $state<string | null>(null);
  let mic = $state("");
  let microphones = $state<Microphone[]>([]);
  let phoneMic = $state("");
  let inputDevices = $state<InputDevice[]>([]);
  let phoneMicProblem = $state<string | null>(null);
  let apiKey = $state("");
  let displayName = $state("");
  let summaryModel = $state("");
  let embeddingModel = $state("");
  let askModel = $state("");
  let summaryPrompt = $state("");
  let autostart = $state(false);
  let meetingScreenshots = $state(false);
  let keepRecordings = $state(false);
  let keepRecordingsProblem = $state<string | null>(null);
  let screenshotsProblem = $state<string | null>(null);
  let textFont = $state("");
  let textSize = $state(15);
  let notesFont = $state("");
  let notesSize = $state(14);
  let theme = $state<Theme>("system");
  let fonts = $state<string[]>([]);
  let message = $state<{ ok: boolean; text: string } | null>(null);
  let spend = $state<SpendSummary | null>(null);
  let checkForUpdates = $state(true);
  let updates = $state<UpdateStatus | null>(null);
  let updatesProblem = $state<string | null>(null);
  let copied = $state(false);
  let keyProblem = $state<string | null>(null);
  /** Which settings apply on this platform: everything on the desktop, less on the phone. Unknown until loaded. */
  const applies = $derived(view?.applicable ?? null);

  // Everything the Save button writes, so the save bar can tell when something has changed.
  const snapshot = () =>
    JSON.stringify([
      transcription, sttModel, localModel, mic, displayName, summaryModel, embeddingModel, askModel, summaryPrompt, autostart, textFont, textSize, notesFont, notesSize, theme,
    ]);
  let saved = $state("");
  const dirty = $derived(view !== null && (apiKey !== "" || snapshot() !== saved));
  const customPrompt = $derived(view !== null && summaryPrompt !== view.defaultSummaryPrompt);

  $effect(() => {
    api.getSettings().then((v) => {
      view = v;
      // Only what applies here is asked about, so the phone isn't asked for desktop-only things it can't answer.
      if (v.applicable.desktopRecording) api.listMicrophones().then((m) => (microphones = m)).catch(() => (microphones = []));
      if (v.applicable.phoneMic) listInputDevices();
      if (v.applicable.localTranscription) watchLocal();
      if (v.applicable.updates) watchUpdates();
      if (v.applicable.appearance) {
        api
          .listFonts()
          .catch(() => [])
          .then((installed) => (fonts = [...new Set([...BUNDLED_FONTS, ...installed])].sort((a, b) => a.localeCompare(b))));
      }
      transcription = v.transcription;
      sttModel = v.sttModel;
      localModel = v.localModel;
      mic = v.mic ?? "";
      phoneMic = v.phoneMic ?? "";
      displayName = v.displayName;
      summaryModel = v.summaryModel;
      embeddingModel = v.embeddingModel;
      askModel = v.askModel;
      summaryPrompt = v.summaryPrompt ?? v.defaultSummaryPrompt;
      autostart = v.autostart;
      meetingScreenshots = v.meetingScreenshots;
      keepRecordings = v.keepRecordings;
      checkForUpdates = v.checkForUpdates;
      ({ textFont, textSize, notesFont, notesSize, theme } = v);
      saved = snapshot();
    });
    return () => unwatch.forEach((stop) => stop());
  });

  /** Stops the listeners started once the settings are loaded. */
  const unwatch: (() => void)[] = [];
  const watch = (event: string, handler: () => void) => {
    const unlisten = listen(event, handler);
    unwatch.push(() => void unlisten.then((f) => f()));
  };

  const loadSpend = () => api.spendSummary().then((s) => (spend = s));

  // Kept current while a Meeting records or summarizes in the background.
  $effect(() => {
    loadSpend();
    const unlisten = listen(EVENTS.spend, loadSpend);
    return () => void unlisten.then((f) => f());
  });

  const loadLocal = () =>
    api
      .localStatus()
      .then((l) => (local = l))
      .catch((e) => (localProblem = String(e)));

  // Lists the GPUs when Settings opens, and follows downloads as they run.
  function watchLocal() {
    loadLocal();
    watch(EVENTS.localModels, loadLocal);
  }

  // Free GPU memory changes as other apps run: look again whenever Local is chosen.
  $effect(() => {
    if (transcription === "local" && applies?.localTranscription) loadLocal();
  });

  const selectedLocal = $derived(local?.models.find((m) => m.id === localModel) ?? null);
  /** A GPU that is there but lacks room for the selected model, such as one a game is using. */
  const busyGpu = $derived(selectedLocal && !selectedLocal.device ? ([...(local?.gpus ?? [])].sort((a, b) => b.free - a.free)[0] ?? null) : null);

  async function localAction(action: () => Promise<void>) {
    localProblem = null;
    try {
      await action();
    } catch (e) {
      localProblem = String(e);
    }
    await loadLocal();
  }

  async function deleteModel(model: LocalModelView) {
    const accepted = await ask(
      `Delete ${model.id} (${formatGb(model.size)})? Local transcription can't record with it until it is downloaded again.`,
      { title: "Delete local model?", kind: "warning", okLabel: "Delete", cancelLabel: "Keep" },
    );
    if (accepted) await localAction(() => api.deleteLocalModel(model.id));
  }

  const loadUpdates = () => api.updateStatus().then((u) => (updates = u));

  function watchUpdates() {
    loadUpdates();
    watch(EVENTS.update, loadUpdates);
  }

  /** Saved at once, apart from the Save button. */
  async function toggleUpdates(event: Event) {
    const enabled = (event.currentTarget as HTMLInputElement).checked;
    updatesProblem = null;
    try {
      checkForUpdates = (await api.setCheckForUpdates(enabled)).checkForUpdates;
    } catch (e) {
      checkForUpdates = !enabled;
      updatesProblem = String(e);
    }
  }

  async function copyCommand(command: string) {
    try {
      await navigator.clipboard.writeText(command);
      copied = true;
      setTimeout(() => (copied = false), 2000);
    } catch {
      copied = false;
    }
  }

  const monthName = (year: number, month: number) =>
    new Date(year, month - 1).toLocaleDateString(undefined, { month: "long", year: "numeric" });
  const isThisMonth = (year: number, month: number) => {
    const now = new Date();
    return year === now.getFullYear() && month === now.getMonth() + 1;
  };

  // Keep a saved microphone selectable even while it is unplugged.
  const missingMic = $derived(mic !== "" && !microphones.some((m) => m.name === mic));

  /** Saved at once, apart from the Save button. Turning it on needs the user's consent first. */
  async function toggleScreenshots(event: Event) {
    const checkbox = event.currentTarget as HTMLInputElement;
    const enabled = checkbox.checked;
    checkbox.checked = meetingScreenshots;
    screenshotsProblem = null;
    try {
      if (enabled) {
        const accepted = await ask(
          "Tiro will save a screenshot of the meeting app's window whenever its content changes, while a Meeting is recording.\n\n" +
            "Anything drawn in that window is captured: shared screens, video, chat, and notifications the app shows itself. " +
            "Other windows that cover it are not captured.\n\n" +
            "Screenshots are stored in the Meeting folder alongside the Transcript, and are deleted with the Meeting.",
          { title: "Capture meeting screenshots?", kind: "warning", okLabel: "Capture screenshots", cancelLabel: "Don't capture" },
        );
        if (!accepted) return;
      }
      meetingScreenshots = (await api.setMeetingScreenshots(enabled)).meetingScreenshots;
    } catch (e) {
      screenshotsProblem = String(e);
    }
  }

  /** The connected headset mics, listed again when the choice is opened so a mic plugged in since shows up. */
  function listInputDevices() {
    api.listInputDevices().then((d) => (inputDevices = d)).catch(() => (inputDevices = []));
  }

  /** Saved at once, apart from the Save button. */
  async function choosePhoneMic(event: Event) {
    const select = event.currentTarget as HTMLSelectElement;
    const chosen = select.value;
    phoneMicProblem = null;
    try {
      phoneMic = (await api.setPhoneMic(chosen || null)).phoneMic ?? "";
    } catch (e) {
      select.value = phoneMic;
      phoneMicProblem = String(e);
    }
  }

  /** Saved at once, apart from the Save button. */
  async function toggleKeepRecordings(event: Event) {
    const checkbox = event.currentTarget as HTMLInputElement;
    const keep = checkbox.checked;
    checkbox.checked = keepRecordings;
    keepRecordingsProblem = null;
    try {
      keepRecordings = (await api.setKeepRecordings(keep)).keepRecordings;
    } catch (e) {
      keepRecordingsProblem = String(e);
    }
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!view) return;
    const { applicable } = view;
    message = null;
    try {
      await api.saveSettings(transcription, sttModel, localModel, mic || null, apiKey || null);
      view = await api.saveSummarySettings(summaryModel, summaryPrompt, displayName, embeddingModel, askModel);
      if (applicable.desktopRecording) await api.setAutostart(autostart);
      if (applicable.appearance) {
        view = await api.saveAppearance({ textFont, textSize, notesFont, notesSize, theme });
        ({ textFont, notesFont } = view);
        applyAppearance(view);
      }
      apiKey = "";
      keyProblem = null;
      saved = snapshot();
      message = {
        ok: true,
        text: applicable.appearance
          ? "Saved. Fonts and the theme apply now; other changes apply to the next recording and the next Summary."
          : "Saved. Changes apply to the next recording and the next Summary.",
      };
    } catch (e) {
      message = { ok: false, text: String(e) };
    }
  }

  /** Forgets the key at once, apart from the Save button. */
  async function removeKey() {
    keyProblem = null;
    const accepted = await ask("Summaries, Search by meaning, Ask and Cloud transcription stop working until you set a new key.", {
      title: "Remove the OpenRouter API key?",
      kind: "warning",
      okLabel: "Remove",
      cancelLabel: "Keep",
    });
    if (!accepted) return;
    try {
      view = await api.removeApiKey();
      apiKey = "";
    } catch (e) {
      keyProblem = String(e);
    }
  }
</script>

<form class="settings" onsubmit={save}>
  <div class="scroll">
    <div class="page">
      <h1>Settings</h1>

      {#if applies?.desktopRecording}
      <section class="card" aria-labelledby="s-recording">
        <header>
          <h2 id="s-recording">Recording</h2>
          <p>What Tiro listens to, and when it runs.</p>
        </header>
        <div class="field">
          <label for="mic">Microphone (You)</label>
          <select id="mic" bind:value={mic}>
            <option value="">System default input</option>
            {#each microphones as m (m.name)}<option value={m.name}>{m.description}</option>{/each}
            {#if missingMic}<option value={mic}>{mic} (not connected)</option>{/if}
          </select>
          <p class="callout warn tip">
            The Others Track always records what plays through the default output. Use headphones if you can: without
            them the mic hears the remote voices too. Tiro echo-cancels the mic when PipeWire allows it and drops You
            words that repeat Others, but headphones give the cleanest Transcript.
          </p>
        </div>

        <div class="checks">
          <label class="check">
            <span class="text">
              <span class="label">Start Tiro when I log in</span>
              <span class="hint">Starts in the tray. Adds or removes <code>~/.config/autostart/tiro.desktop</code>.</span>
            </span>
            <input type="checkbox" bind:checked={autostart} />
          </label>

          <div class="check-row">
            <label class="check">
              <span class="text">
                <span class="label">Capture screenshots of the meeting window</span>
                <span class="hint">Saved as soon as you change it. Needs KWin authorization, which the installed RPM provides.</span>
              </span>
              <input type="checkbox" checked={meetingScreenshots} onchange={toggleScreenshots} />
            </label>
            {#if screenshotsProblem}<p class="problem">{screenshotsProblem}</p>{/if}
          </div>
        </div>
      </section>
      {/if}

      {#if applies?.phoneMic}
      <section class="card" aria-labelledby="s-phone-recording">
        <header>
          <h2 id="s-phone-recording">Recording</h2>
          <p>What Tiro records an in-person Meeting with.</p>
        </header>
        <div class="field">
          <label for="phone-mic">Microphone</label>
          <select id="phone-mic" value={phoneMic} onfocus={listInputDevices} onchange={choosePhoneMic}>
            {#each phoneMicChoices(inputDevices, phoneMic || null) as choice (choice.value)}
              <option value={choice.value}>{choice.label}</option>
            {/each}
          </select>
          <p class="hint">
            A wired, Bluetooth or USB headset mic, such as a lapel mic for a talk, can record instead of the phone. If it
            disconnects during a Meeting, recording carries on with the phone's microphones. Saved as soon as you change it.
          </p>
          {#if phoneMicProblem}<p class="problem">{phoneMicProblem}</p>{/if}
        </div>
      </section>
      {/if}

      <section class="card" aria-labelledby="s-transcription">
        <header>
          <h2 id="s-transcription">Transcription</h2>
          {#if applies?.localTranscription}
            <p>Where each Chunk of a Meeting's audio is turned into text. "Retry failed Chunks" uses this choice too.</p>
          {:else}
            <p>Each Chunk of a Meeting's audio is sent to OpenRouter, with zero-data-retention providers only.</p>
          {/if}
        </header>
        {#if applies?.localTranscription}
        <div class="modes" role="radiogroup" aria-label="Transcribe">
          <label class="mode">
            <input type="radio" name="transcription" value="cloud" bind:group={transcription} />
            <span class="text">
              <span class="label">Cloud</span>
              <span class="hint">OpenRouter, with zero-data-retention providers only. About $0.22 per hour of audio.</span>
            </span>
          </label>
          <label class="mode">
            <input type="radio" name="transcription" value="local" bind:group={transcription} />
            <span class="text">
              <span class="label">Local</span>
              <span class="hint">Whisper on this machine. Free, and no audio leaves it.</span>
            </span>
          </label>
        </div>
        {/if}

        {#if transcription === "cloud" || !applies?.localTranscription}
          <div class="field">
            <label for="model">Speech-to-text model</label>
            <input id="model" class="mono" list="models" bind:value={sttModel} autocomplete="off" spellcheck="false" />
            <datalist id="models">
              {#each KNOWN_MODELS as model}<option value={model}></option>{/each}
            </datalist>
            <p class="hint">Any OpenRouter transcription model ID. Uses the API key under OpenRouter.</p>
          </div>
        {:else}
          <div class="field">
            <span class="label" id="local-models">Model</span>
            <div class="models" role="radiogroup" aria-labelledby="local-models">
              {#each local?.models ?? [] as model (model.id)}
                <div class="model">
                  <label class="pick">
                    <input type="radio" name="local-model" value={model.id} bind:group={localModel} />
                    <span class="text">
                      <span class="label mono">{model.id}</span>
                      <span class="hint">
                        {LOCAL_MODELS[model.id]}
                        {formatGb(model.size)}{model.state === "ready" ? ", downloaded" : ""}.
                        {#if model.id === "large-v3" && !model.device}<strong class="slow">Very slow on the CPU.</strong>{/if}
                      </span>
                    </span>
                  </label>
                  <div class="actions">
                    {#if model.state === "downloading"}
                      <button type="button" onclick={() => localAction(() => api.cancelLocalDownload(model.id))}>Cancel</button>
                    {:else if model.state === "ready"}
                      <button type="button" onclick={() => deleteModel(model)}>Delete</button>
                    {:else}
                      <button type="button" onclick={() => localAction(() => api.downloadLocalModel(model.id))}>
                        {model.state === "partial" ? "Resume download" : "Download"}
                      </button>
                      {#if model.state === "partial"}
                        <button type="button" class="link" onclick={() => deleteModel(model)}>Discard</button>
                      {/if}
                    {/if}
                  </div>
                  {#if model.state === "downloading" || model.state === "partial"}
                    <div class="progress">
                      <progress max={model.size} value={model.downloaded}></progress>
                      <span>{formatGb(model.downloaded)} of {formatGb(model.size)}</span>
                    </div>
                  {/if}
                  {#if model.problem}<p class="problem">{model.problem}</p>{/if}
                </div>
              {/each}
            </div>
            {#if localProblem}<p class="problem">{localProblem}</p>{/if}
          </div>

          {#if selectedLocal && selectedLocal.state !== "ready"}
            <p class="callout warn" role="status">
              Local can't record until {selectedLocal.id} is downloaded. Download it above, or choose Cloud.
            </p>
          {/if}

          {#if selectedLocal}
            <div class="field">
              <span class="label">Runs on</span>
              {#if selectedLocal.device}
                <p class="device">{selectedLocal.device.name} · {formatMemory(selectedLocal.device.total)}</p>
              {:else}
                <p class="device">CPU</p>
                <p class="callout warn">
                  {#if busyGpu}
                    {busyGpu.name} has only {formatMemory(busyGpu.free)} free, too little for {selectedLocal.id}, so this runs on the
                    CPU. Close what's using the GPU, then reopen Settings to check again.
                  {:else}
                    No usable GPU was found, so this runs on the CPU.
                  {/if}
                  The CPU is slower than the Meeting, so the Transcript and Summary arrive after it ends: with
                  large-v3-turbo, roughly 40–50 minutes after a one-hour Meeting.
                </p>
              {/if}
            </div>
          {/if}
        {/if}
        {#if applies?.keepRecordings}
          <div class="checks">
            <div class="check-row">
              <label class="check">
                <span class="text">
                  <span class="label">Keep recordings</span>
                  <span class="hint">Keeps each Chunk's audio in the Meeting's folder once it is transcribed, instead of deleting it. Saved as soon as you change it.</span>
                </span>
                <input type="checkbox" checked={keepRecordings} onchange={toggleKeepRecordings} />
              </label>
              {#if keepRecordingsProblem}<p class="problem">{keepRecordingsProblem}</p>{/if}
            </div>
          </div>
        {/if}
      </section>

      {#if applies?.updates}
      <section class="card" aria-labelledby="s-updates">
        <header>
          <h2 id="s-updates">Updates</h2>
          <p>{updates ? `This is Tiro ${updates.current}.` : ""} New versions are published as releases on GitHub.</p>
        </header>
        <div class="checks">
          <div class="check-row">
            <label class="check">
              <span class="text">
                <span class="label">Check for updates</span>
                <span class="hint">At startup and once a day. Saved as soon as you change it. When off, Tiro never contacts GitHub.</span>
              </span>
              <input type="checkbox" checked={checkForUpdates} onchange={toggleUpdates} />
            </label>
            {#if updatesProblem}<p class="problem">{updatesProblem}</p>{/if}
          </div>
        </div>
        {#if updates?.available}
          <div class="available">
            <span>Tiro {updates.available} is available.</span>
            <button type="button" onclick={() => api.installUpdate()} disabled={updates.busy}>
              {updates.busy ? "Updating…" : "Update…"}
            </button>
          </div>
          {#if updates.manualCommand}
            <div class="callout warn manual" role="alert">
              <p>The update was downloaded but couldn't be installed through the system's password prompt. Quit Tiro, then run:</p>
              <div class="command">
                <code>{updates.manualCommand}</code>
                <button type="button" onclick={() => updates?.manualCommand && copyCommand(updates.manualCommand)}>
                  {copied ? "Copied" : "Copy"}
                </button>
              </div>
            </div>
          {/if}
        {/if}
      </section>
      {/if}

      <section class="card" aria-labelledby="s-openrouter">
        <header>
          <h2 id="s-openrouter">OpenRouter</h2>
          <p>
            Summaries, search by meaning, Ask and Cloud transcription run through your account. Only zero-data-retention
            models work with it.
          </p>
        </header>
        <div class="field">
          <label for="key">API key</label>
          <input id="key" type="password" bind:value={apiKey} placeholder={view?.keyProblem ? "sk-or-…" : "•••••••• (set — type to replace)"} autocomplete="off" />
          {#if view}
            {#if view.keyProblem}<p class="problem">{view.keyProblem}</p>{/if}
            {#if view.applicable.removeKey}
              <p class="hint">Stored only in {view.keyPath}. It is never shown again: type a new one to replace it.</p>
              {#if !view.keyProblem}
                <button type="button" class="link remove" onclick={removeKey}>Remove key</button>
              {/if}
              {#if keyProblem}<p class="problem">{keyProblem}</p>{/if}
            {:else}
              <p class="hint">Stored only in <code>{view.keyPath}</code> with mode 0600.</p>
            {/if}
          {/if}
        </div>

        <div class="field">
          <label for="summary-model">Summary model</label>
          <input id="summary-model" class="mono" bind:value={summaryModel} autocomplete="off" spellcheck="false" />
          <p class="hint">Any OpenRouter chat model ID.</p>
        </div>

        <div class="field">
          <label for="embedding-model">Embedding model</label>
          <input id="embedding-model" class="mono" bind:value={embeddingModel} autocomplete="off" spellcheck="false" />
          <p class="hint">
            Any OpenRouter embedding model ID, for Search by meaning. Leave it blank to search by keywords and Tags only.
            A new model embeds every Meeting again.
          </p>
        </div>

        <div class="field">
          <label for="ask-model">Ask model</label>
          <input id="ask-model" class="mono" bind:value={askModel} autocomplete="off" spellcheck="false" />
          <p class="hint">Any OpenRouter chat model ID, to answer questions asked of the Meetings. Leave it blank to turn Ask off.</p>
        </div>
      </section>

      <section class="card" aria-labelledby="s-spend">
        <header>
          <h2 id="s-spend">Spend</h2>
          <p>What OpenRouter has charged for Tiro's requests, deleted Meetings included.</p>
        </header>
        {#if spend && spend.months.length}
          {@const first = spend.months[spend.months.length - 1]}
          <dl class="months">
            {#each spend.months as m (`${m.year}-${m.month}`)}
              <div>
                <dt>{monthName(m.year, m.month)}{#if isThisMonth(m.year, m.month)}<span class="so-far">so far</span>{/if}</dt>
                <dd>{formatUsd(m.total)}</dd>
              </div>
            {/each}
            <div class="total">
              <dt>Total since {monthName(first.year, first.month)}</dt>
              <dd>{formatUsd(spend.total)}</dd>
            </div>
          </dl>
        {:else if spend}
          <p class="hint">Spend is recorded from now on. Nothing has been spent yet.</p>
        {/if}
      </section>

      <section class="card" aria-labelledby="s-summaries">
        <header>
          <h2 id="s-summaries">Summaries</h2>
          <p>How a Meeting is written up once it ends.</p>
        </header>
        <div class="field">
          <label for="name">Your name</label>
          <input id="name" bind:value={displayName} placeholder="You" autocomplete="off" />
          <p class="hint">Replaces “You” in Summaries and exports, and names you as the owner of your action items.</p>
        </div>

        <details class="field" open={customPrompt}>
          <summary>
            Summary prompt <span class="state">{customPrompt ? "Customized" : "Default"}</span>
          </summary>
          <textarea id="summary-prompt" aria-label="Summary prompt" bind:value={summaryPrompt} rows="14" spellcheck="false"></textarea>
          <p class="hint">
            Placeholders: <code>{"{{title}}"}</code>, <code>{"{{date}}"}</code>, <code>{"{{duration}}"}</code>,
            <code>{"{{display_name}}"}</code>, <code>{"{{length}}"}</code> (target words), <code>{"{{notes}}"}</code>,
            <code>{"{{transcript}}"}</code>. Keep the <code>Title:</code> line so the Meeting gets a title.
          </p>
          <p class="hint">An edited prompt is used for in-person Meetings too, in place of the one written for a single room microphone.</p>
          {#if customPrompt}
            <button type="button" class="link" onclick={() => view && (summaryPrompt = view.defaultSummaryPrompt)}>Reset to default</button>
          {/if}
        </details>
      </section>

      {#if applies?.appearance}
      <section class="card" aria-labelledby="s-appearance">
        <header>
          <h2 id="s-appearance">Appearance</h2>
          <p>Leave a font blank for the default.</p>
        </header>
        <div class="field">
          <label for="theme">Theme</label>
          <select id="theme" bind:value={theme}>
            <option value="system">Follow system</option>
            <option value="light">Light</option>
            <option value="dark">Dark</option>
          </select>
        </div>

        <div class="field">
          <label for="text-font">Text font</label>
          <div class="font">
            <input id="text-font" list="fonts" bind:value={textFont} autocomplete="off" spellcheck="false" />
            <input type="number" aria-label="Text size (px)" min="8" max="32" bind:value={textSize} />
            <span>px</span>
          </div>
          <p class="hint">Used for Summaries, the Transcript and the rest of the app. Other text sizes scale with it.</p>
        </div>

        <div class="field">
          <label for="notes-font">Notes font</label>
          <div class="font">
            <input id="notes-font" list="fonts" bind:value={notesFont} autocomplete="off" spellcheck="false" />
            <input type="number" aria-label="Notes size (px)" min="8" max="32" bind:value={notesSize} />
            <span>px</span>
          </div>
          <p class="hint">Used while editing Notes; the Preview uses the text font.</p>
        </div>
        <datalist id="fonts">
          {#each fonts as font}<option value={font}></option>{/each}
        </datalist>
      </section>
      {/if}
    </div>
  </div>

  <footer>
    <div class="save">
      {#if message && !(message.ok && dirty)}
        <span class={message.ok ? "ok" : "problem"} role={message.ok ? "status" : "alert"}>{message.text}</span>
      {:else if dirty}
        <span class="pending">Unsaved changes</span>
      {/if}
      <button class="primary" type="submit" disabled={!dirty}>Save</button>
    </div>
  </footer>
</form>

<style>
  .settings {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 2.86rem 3.43rem 3.43rem;
  }
  .page {
    max-width: 51.43rem;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 2rem;
  }
  h1 {
    margin: 0;
    font-size: 2.14rem;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 1.29rem;
    padding: 1.71rem;
    border: 1px solid var(--border);
    border-radius: 16px;
    background: var(--surface);
  }
  header h2 {
    margin: 0 0 0.29rem;
    font-size: 1.14rem;
  }
  header p {
    margin: 0;
    color: var(--muted);
    line-height: 1.5;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 0.43rem;
    min-width: 0;
  }
  .field > label,
  .label,
  summary {
    font-weight: 500;
  }
  .field input:not([type="checkbox"], [type="radio"]),
  .field select {
    height: 3.14rem;
    padding-block: 0;
    min-width: 0;
  }
  input.mono {
    font-size: 0.93rem;
  }
  .tip {
    margin: 0.29rem 0 0;
    font-size: 0.93rem;
  }
  /* Cloud or Local, and the local models: a radio on the left, its description beside it. */
  .modes,
  .models {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: 12px;
  }
  .modes > * + *,
  .models > * + * {
    border-top: 1px solid var(--border);
  }
  .mode,
  .pick {
    display: flex;
    align-items: flex-start;
    gap: 0.86rem;
    cursor: pointer;
  }
  .mode {
    padding: 0.86rem 1rem;
  }
  .mode input,
  .pick input {
    flex: none;
    margin: 0.21rem 0 0;
    width: 1.14rem;
    height: 1.14rem;
  }
  .mode .text,
  .pick .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.21rem;
  }
  .model {
    display: grid;
    grid-template-columns: 1fr auto;
    align-items: center;
    gap: 0.57rem 1.14rem;
    padding: 0.86rem 1rem;
  }
  .model .actions {
    display: flex;
    align-items: center;
    gap: 0.57rem;
  }
  .model .progress,
  .model .problem {
    grid-column: 1 / -1;
  }
  .progress {
    display: flex;
    align-items: center;
    gap: 0.86rem;
    font-size: 0.93rem;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .progress progress {
    flex: 1;
    min-width: 0;
  }
  .slow {
    color: var(--danger);
    font-weight: 500;
  }
  .device {
    margin: 0;
  }
  .label.mono {
    font-family: var(--font-mono);
    font-size: 0.93rem;
  }
  .checks {
    display: flex;
    flex-direction: column;
    margin: -0.29rem 0;
  }
  .checks > * + * {
    border-top: 1px solid var(--border);
  }
  /* The label and its description on the left, the checkbox on the right. */
  .check {
    display: flex;
    align-items: center;
    gap: 1.14rem;
    padding: 1.14rem 0;
    cursor: pointer;
  }
  .check .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.21rem;
  }
  .check input {
    flex: none;
    margin: 0;
    width: 1.43rem;
    height: 1.43rem;
  }
  .check-row .problem {
    margin: -0.57rem 0 1.14rem;
  }
  .available {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1.14rem;
  }
  .available button,
  .command button {
    flex: none;
  }
  .manual p {
    margin: 0 0 0.71rem;
  }
  .command {
    display: flex;
    align-items: center;
    gap: 0.86rem;
  }
  .command code {
    flex: 1;
    min-width: 0;
    user-select: all;
  }
  .months {
    display: flex;
    flex-direction: column;
    margin: -0.29rem 0;
  }
  .months div {
    display: flex;
    justify-content: space-between;
    gap: 1.14rem;
    padding: 0.71rem 0;
  }
  .months div + div {
    border-top: 1px solid var(--border);
  }
  .months dt,
  .months dd {
    margin: 0;
  }
  .months dd {
    font-variant-numeric: tabular-nums;
  }
  .months .so-far {
    margin-left: 0.3em;
    color: var(--muted);
  }
  .months .total {
    font-weight: 600;
  }
  .hint {
    margin: 0;
    color: var(--muted);
    font-size: 0.93rem;
    line-height: 1.5;
  }
  .problem {
    margin: 0;
    color: var(--danger);
  }
  .ok {
    color: var(--ok);
  }
  .pending {
    color: var(--muted);
  }
  .font {
    display: flex;
    align-items: center;
    gap: 0.57rem;
  }
  .font input:first-child {
    flex: 1;
    min-width: 0;
  }
  .font input[type="number"] {
    flex: none;
    width: 5.71rem;
  }
  .font span {
    color: var(--muted);
  }
  summary {
    cursor: pointer;
    display: flex;
    align-items: baseline;
    gap: 10px;
  }
  summary .state {
    font-weight: 400;
    font-size: 0.86rem;
    color: var(--muted);
  }
  /* WebKitGTK doesn't lay out <details> content as flex, so space and size its children directly. */
  details[open] summary {
    margin-bottom: 0.71rem;
  }
  details .hint {
    margin-top: 0.43rem;
  }
  .remove {
    align-self: flex-start;
    font-size: 0.93rem;
  }
  details .link {
    display: block;
    margin-top: 0.43rem;
    font-size: 0.93rem;
  }
  code {
    font-family: var(--font-mono);
    font-size: 0.86em;
    word-break: break-all;
  }
  textarea {
    font: 0.93rem/1.5 var(--font-mono);
    resize: vertical;
    display: block;
    width: 100%;
    min-height: 12rem;
  }
  footer {
    padding: 0.86rem 3.43rem;
    border-top: 1px solid var(--border);
    background: var(--surface);
  }
  .save {
    max-width: 51.43rem;
    margin: 0 auto;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 1.14rem;
  }
  .save span {
    font-size: 0.93rem;
  }
  .save button {
    flex: none;
    height: 3.14rem;
    padding: 0 1.57rem;
  }
  @media (max-width: 720px) {
    .scroll {
      padding: 1.43rem 1.14rem 2.29rem;
    }
    .page {
      gap: 1.43rem;
    }
    .card {
      padding: 1.29rem 1.14rem;
    }
    footer {
      padding: 0.71rem 1.14rem;
    }
  }
</style>
