<script>
  // ADR-001 spike (P0-06): Tauri 2 + Svelte 5. Throwaway code.
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, tick } from "svelte";

  let query = $state("");
  let rows = $state([]);
  let total = $state(0);
  let entries = $state([]);
  let input;
  let timeline;
  let lastSearch = 0;

  async function search(q) {
    const id = ++lastSearch;
    const res = await invoke("search", { q });
    if (id !== lastSearch) return; // stale
    rows = res.rows;
    total = res.total;
  }

  const frame = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
  const pct = (v, p) => { const s = [...v].sort((a, b) => a - b); return s.length ? s[Math.round((s.length - 1) * p)] : 0; };

  async function bench() {
    const text = "müller anna";
    const latency = [];
    const keys = [...text.split(""), ...text.split("").map(() => "\b")];
    for (const k of keys) {
      await new Promise((r) => setTimeout(r, 30));
      const t0 = performance.now();
      query = k === "\b" ? query.slice(0, -1) : query + k;
      input.value = query;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      await search(query);
      await tick();
      await frame();
      latency.push(performance.now() - t0);
    }
    // Scroll the timeline one step per animation frame; record frame intervals.
    const intervals = [];
    let last = performance.now();
    while (timeline.scrollTop + timeline.clientHeight < timeline.scrollHeight - 2 && intervals.length < 700) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = performance.now();
      intervals.push(now - last);
      last = now;
      timeline.scrollTop += 40;
    }
    await invoke("report", {
      latencyP50: pct(latency, 0.5), latencyP95: pct(latency, 0.95), latencyMax: pct(latency, 1),
      frameP50: pct(intervals, 0.5), frameP95: pct(intervals, 0.95), frameMax: pct(intervals, 1),
      slowFrames: intervals.filter((d) => d > 20).length, frames: intervals.length, keystrokes: latency.length,
    });
  }

  onMount(async () => {
    entries = await invoke("entries");
    await search("");
    input.focus();
    if ((await invoke("is_bench"))) setTimeout(bench, 500);
  });
</script>

<main>
  <section class="left">
    <input bind:this={input} aria-label="Patientensuche" placeholder="Patient suchen (Name, Geburtsdatum, Nr.)"
      value={query} oninput={(e) => { query = e.target.value; search(query); }} />
    <div class="status">{total} Treffer</div>
    <ul class="list">
      {#each rows as p (p.no)}
        <li><span class="no">{p.no}</span><div><b>{p.name}</b><small>{p.birth} · {p.city}</small></div></li>
      {/each}
    </ul>
  </section>
  <section class="right">
    <h2>Karteikarte (Zeitstrahl)</h2>
    <div class="timeline" bind:this={timeline}>
      {#each entries as e}
        <article><div><span class="date">{e.date}</span> <span class="kind">{e.kind}</span></div><p>{e.body}</p></article>
      {/each}
    </div>
  </section>
</main>

<style>
  :global(body) { margin: 0; font-family: system-ui, sans-serif; }
  main { display: flex; height: 100vh; }
  .left { width: 420px; display: flex; flex-direction: column; padding: 8px; gap: 6px; }
  .right { flex: 1; display: flex; flex-direction: column; padding: 8px; min-width: 0; }
  input { font-size: 15px; padding: 6px; }
  .status { color: #666; }
  .list { list-style: none; margin: 0; padding: 0; overflow-y: auto; flex: 1; }
  .list li { display: flex; gap: 8px; height: 44px; align-items: center; }
  .list small { display: block; color: #666; }
  .no { width: 50px; color: #888; }
  .timeline { overflow-y: auto; flex: 1; }
  article { padding: 8px; }
  article p { margin: 2px 0 0; white-space: pre-wrap; }
  .date { color: #666; }
  .kind { font-weight: 700; color: #22577a; }
  h2 { margin: 0 0 8px; }
</style>
