// TECHNICAL 18.1, 9.10, AGT-J7: the profile manager. A plain DOM app over `window.watane.call("manage.<fn>", args)`.
// Nothing from the kernel is set as markup: every kernel string goes in through `textContent` or an input's `value`.

export interface Watane { call(fn: string, args: object): Promise<unknown>; on?(handler: (message: any) => void): unknown }

interface Stored { name: string; digest: string; rev: number; bytes: number; offer: string | null; stale: boolean; gone?: boolean }
interface Allowed { profile: string; digest: string; standing: string }
interface Client { identity: string; allowed: Allowed[]; asking: string[] }
interface Offer { name: string; description: string; digest: string; bytes: number; "adopted-as": string[] }
interface StoredSkill { name: string; offer: string; digest: string; rev: number; bytes: number; stale: boolean; gone: boolean }
interface SkillOffer { name: string; description: string; digest: string; bytes: number; "adopted-as": string[] }
interface OfferedSkill { name: string; description: string; files: { path: string; content: string }[] }
interface Refusal { field: string; backend?: string; model?: string; reason: string }

/** A failed call: `kind` is the error case ("not-owner", "busy", "refused", "backend", ...), `payload` its value. */
class Failure extends Error {
  constructor(public kind: string, public payload?: unknown) { super(kind); }
}

const PROFILES_PAGE = 64, CLIENTS_PAGE = 16, OFFERS_PAGE = 16;
const PAGE_LIMIT = 1000; // pages of one list; a kernel that never ends a list cannot hold the view

export function mountManager(root: HTMLElement, w: Watane, opts: { pollMs?: number } = {}): { destroy(): void } {
  const pollMs = opts.pollMs ?? 1500;
  type Phase = "closed" | "waiting" | "open";
  const s = {
    phase: "closed" as Phase,
    code: "",
    notice: "" as string,
    refusals: [] as Refusal[],
    error: false,
    profiles: [] as Stored[],
    clients: [] as Client[],
    offers: [] as Offer[],
    offersFailed: false,
    skills: [] as StoredSkill[], skillOffers: [] as SkillOffer[], skillOffersFailed: false,
    skillView: null as { name: string; digest: string; record: OfferedSkill } | null,
    skillAs: {} as Record<string,string>,
    editName: "", editText: "", selected: "",
    offerView: null as { name: string; digest: string; text: string } | null,
    adoptAs: {} as Record<string, string>,
    allowPick: {} as Record<string, string>,
  };
  let dead = false, timer: ReturnType<typeof setTimeout> | undefined, run = 0;

  async function call(fn: string, args: object): Promise<unknown> {
    let r: any;
    try { r = await w.call(fn.startsWith("skill-manage.") ? fn : `manage.${fn}`, args); }
    catch (e) { throw new Failure("host", (e as Error)?.message ?? String(e)); }
    if (r && typeof r === "object" && !Array.isArray(r) && "err" in r) {
      const e = r.err;
      if (typeof e === "string") throw new Failure(e);
      const k = e && typeof e === "object" ? Object.keys(e)[0] : undefined;
      throw new Failure(k ?? "unknown", k === undefined ? undefined : e[k]);
    }
    return r && typeof r === "object" && !Array.isArray(r) && "ok" in r ? r.ok : r;
  }

  /** The words for a failed change: `refused` lists each field and reason; `busy` and `backend` show theirs. */
  function say(msg: string, error = false, refusals: Refusal[] = []) { s.notice = msg; s.error = error; s.refusals = refusals; }
  function fail(e: unknown) {
    const f = e instanceof Failure ? e : new Failure("host", String(e));
    if (f.kind === "not-owner") { backToClosed("Open the manager in the app first"); return; }
    if (f.kind === "refused") {
      const list = Array.isArray(f.payload) ? (f.payload as Refusal[]) : [];
      say("Refused", true, list);
    } else if (f.kind === "busy") say(`Busy${typeof f.payload === "string" && f.payload ? `: ${f.payload}` : ""}`, true);
    else if (f.kind === "backend") say(`Backend error${typeof f.payload === "string" && f.payload ? `: ${f.payload}` : ""}`, true);
    else say(`${f.kind}${typeof f.payload === "string" && f.payload ? `: ${f.payload}` : ""}`, true);
  }
  const staleOfferRefusal = (e: unknown) => e instanceof Failure && e.kind === "refused"
    && Array.isArray(e.payload)
    && e.payload.some((r: Refusal) => r.field === "offer" && r.reason === "no longer offered");
  function dropRefusedOffer(e: unknown, name: string) {
    if (!staleOfferRefusal(e)) return;
    s.offers = s.offers.filter((offer) => offer.name !== name);
    if (s.offerView?.name === name) s.offerView = null;
  }
  function backToClosed(msg: string) {
    run++; clearTimeout(timer);
    s.phase = "closed"; s.profiles = []; s.clients = []; s.offers = []; s.skills = []; s.skillOffers = []; s.skillView = null; s.selected = ""; s.editName = ""; s.editText = ""; s.offerView = null; s.code = "";
    say(msg);
  }

  async function pageAll<T>(fn: string, first: (after: T[]) => object, size: number): Promise<T[]> {
    const all: T[] = [];
    for (let i = 0; i < PAGE_LIMIT; i++) {
      const got = await call(fn, first(all));
      if (!Array.isArray(got)) throw new Failure("unreadable", `${fn} is not a list`);
      all.push(...(got as T[]));
      if (got.length < size) break;
    }
    return all;
  }
  const loadProfiles = (): Promise<Stored[]> => pageAll<Stored>("profiles", (a) => ({ after: a.length ? a[a.length - 1].name : null, max: PROFILES_PAGE }), PROFILES_PAGE);
  const loadClients = (): Promise<Client[]> => pageAll<Client>("clients", (a) => ({ after: a.length ? a[a.length - 1].identity : null, max: CLIENTS_PAGE }), CLIENTS_PAGE);
  const loadOffers = (): Promise<Offer[]> => pageAll<Offer>("offers", (a) => ({ after: a.length, max: OFFERS_PAGE }), OFFERS_PAGE);

  const loadSkills = (): Promise<StoredSkill[]> => pageAll<StoredSkill>("skill-manage.adopted-skills", (a) => ({ after: a.length ? a[a.length - 1].name : null, max: 16 }), 16);
  const loadSkillOffers = (): Promise<SkillOffer[]> => pageAll<SkillOffer>("skill-manage.skill-offers", (a) => ({ after: a.length, max: 16 }), 16);

  async function loadAll() {
    const mine = ++run;
    try {
      let offers: Offer[] = [];
      let offerError: unknown;
      try { offers = await loadOffers(); }
      catch (e) {
        if (e instanceof Failure && e.kind === "not-owner") throw e;
        offerError = e;
      }
      let skillOffers: SkillOffer[] = [], skillError: unknown;
      try { skillOffers = await loadSkillOffers(); }
      catch (e) { if (e instanceof Failure && e.kind === "not-owner") throw e; skillError = e; }
      const profiles = await loadProfiles();
      const skills = await loadSkills();
      const clients = await loadClients();
      if (mine !== run || dead) return;
      s.profiles = profiles; s.clients = clients; s.offers = offers; s.offersFailed = !!offerError; s.skills = skills; s.skillOffers = skillOffers;
      s.skillOffersFailed = !!skillError; s.phase = "open";
      if (skillError) fail(skillError);
      else if (offerError) fail(offerError);
      else {
        if (s.error) say("");
        if (s.offerView && !offers.some((o) => o.name === s.offerView?.name && o.digest === s.offerView.digest)) s.offerView = null;
        if (s.skillView && !skillOffers.some((o) => o.name === s.skillView?.name && o.digest === s.skillView.digest)) s.skillView = null;
      }
    } catch (e) { if (mine === run && !dead) fail(e); }
    draw();
  }

  async function open() {
    try {
      s.code = String(await call("open", {}));
    } catch (e) { fail(e); draw(); return; }
    s.phase = "waiting"; say(""); draw();
    poll();
  }
  /** Until the lease holds `profiles` answers `not-owner`; the first `ok` is the lease. */
  function poll() {
    const mine = ++run;
    clearTimeout(timer);
    const step = async () => {
      if (dead || mine !== run) return;
      try {
        await loadProfiles(); // probe for the lease; loadAll re-reads after collecting offers
        if (dead || mine !== run) return;
        s.phase = "open"; run++;
        await loadAll();
      } catch (e) {
        if (dead || mine !== run) return;
        if (e instanceof Failure && e.kind === "not-owner") { timer = setTimeout(step, pollMs); return; }
        fail(e); draw();
      }
    };
    timer = setTimeout(step, pollMs);
  }

  async function act(fn: string, args: object, done: (r: unknown) => string | void, after?: () => Promise<void> | void, onError?: (e: unknown) => void) {
    try {
      const r = await call(fn, args);
      const msg = done(r);
      say(msg ?? "");
      if (after) await after();
    } catch (e) {
      fail(e);
      onError?.(e);
    }
    draw();
  }
  const confirmInApp = () => "Confirm in the app";

  // ---- drawing ----
  type Kid = Node | string | null | false;
  function h<K extends keyof HTMLElementTagNameMap>(tag: K, cls: string, ...kids: Kid[]): HTMLElementTagNameMap[K] {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    for (const k of kids) if (k !== null && k !== false) e.append(typeof k === "string" ? document.createTextNode(k) : k);
    return e;
  }
  const btn = (label: string, on: () => void, cls = "") => { const b = h("button", cls, label); b.type = "button"; b.addEventListener("click", on); return b; };
  const short = (d: string) => d.slice(0, 8);
  const chip = (t: string, warn = false) => h("span", warn ? "wm-chip wm-warn" : "wm-chip", t);

  function profileRow(p: Stored): HTMLElement {
    const row = h("li", "wm-row");
    row.dataset.profile = p.name;
    const info = h("div", "wm-grow");
    const nameBtn = btn(p.name, () => selectProfile(p.name), "wm-name");
    info.append(nameBtn, " ", h("span", "wm-muted wm-mono", short(p.digest)), " ", h("span", "wm-muted", `${p.bytes} bytes`));
    row.append(info);
    if (p.offer != null) row.append(chip("adopted from an offer"));
    if (p.stale) row.append(chip("offer changed", true));
    if (p.gone) row.append(chip("no longer offered", true));
    row.append(btn("Delete", () => act("delete-profile", { name: p.name }, confirmInApp)));
    return row;
  }
  async function selectProfile(name: string) {
    try {
      const text = await call("profile", { name });
      s.selected = name; s.editName = name; s.editText = String(text);
    } catch (e) { fail(e); }
    draw();
  }

  function editor(): HTMLElement {
    const card = h("div", "wm-card");
    const nameIn = h("input", "wm-edit-name"); nameIn.type = "text"; nameIn.value = s.editName; nameIn.placeholder = "Profile name"; nameIn.setAttribute("aria-label", "Profile name");
    nameIn.addEventListener("input", () => { s.editName = nameIn.value; });
    const text = h("textarea", "wm-edit-text"); text.value = s.editText; text.setAttribute("aria-label", "Profile text");
    text.addEventListener("input", () => { s.editText = text.value; });
    const save = btn("Save", () => act("put-profile", { name: s.editName, profile: s.editText }, confirmInApp), "wm-primary");
    card.append(h("div", "wm-muted", s.selected ? `Profile ${s.selected}` : "New profile"), nameIn, h("div", ""), text, h("div", ""), save);
    return card;
  }

  function offerRow(o: Offer): HTMLElement {
    const row = h("li", "wm-row");
    row.dataset.offer = o.name;
    const info = h("div", "wm-grow");
    info.append(h("span", "wm-name", o.name), " ", h("span", "wm-muted wm-mono", short(o.digest)), h("div", "wm-muted", o.description));
    if (o["adopted-as"]?.length) info.append(h("div", "wm-muted", `adopted as ${o["adopted-as"].join(", ")}`));
    row.append(info, btn("View", async () => {
      try { s.offerView = { name: o.name, digest: o.digest, text: String(await call("offer-text", { offer: o.name, digest: o.digest })) }; }
      catch (e) {
        fail(e);
        dropRefusedOffer(e, o.name);
      }
      draw();
    }));
    const as = h("input", "wm-adopt-as"); as.type = "text"; as.setAttribute("aria-label", `Adopt ${o.name} as`);
    as.value = s.adoptAs[o.name] ?? o.name;
    as.addEventListener("input", () => { s.adoptAs[o.name] = as.value; });
    row.append(as, btn("Adopt", () => act("adopt", { offer: o.name, digest: o.digest, as: as.value }, confirmInApp, undefined, (e) => dropRefusedOffer(e, o.name))));
    return row;
  }

  function skillRow(v: StoredSkill): HTMLElement {
    const row=h("li","wm-row"); row.dataset.skill=v.name;
    row.append(h("span","wm-grow wm-name",v.name),h("span","wm-muted wm-mono",short(v.digest)));
    if(v.stale) row.append(chip("offer changed",true));
    if(v.gone) row.append(chip("no longer offered",true));
    row.append(btn("Delete skill",()=>act("skill-manage.delete-skill",{name:v.name},confirmInApp)));
    return row;
  }
  function skillOfferRow(v: SkillOffer): HTMLElement {
    const row=h("li","wm-row"); row.dataset.skillOffer=v.name;
    row.append(h("div","wm-grow",h("span","wm-name",v.name)," ",h("span","wm-muted wm-mono",short(v.digest)),h("div","wm-muted",v.description)));
    row.append(btn("View skill",async()=>{
      try { const record=await call("skill-manage.skill-offer-text",{offer:v.name,digest:v.digest}) as OfferedSkill;
        if(!record || record.name!==v.name || !Array.isArray(record.files)) throw new Failure("unreadable","skill offer");
        s.skillView={name:v.name,digest:v.digest,record};
      } catch(e) { fail(e); s.skillView=null; } draw();
    }));
    const as=h("input","wm-adopt-as"); as.type="text"; as.value=s.skillAs[v.name]??v.name;
    as.setAttribute("aria-label",`Adopt skill ${v.name} as`); as.addEventListener("input",()=>{s.skillAs[v.name]=as.value;});
    const adopt=btn("Adopt skill",()=>act("skill-manage.adopt-skill",{offer:v.name,digest:v.digest,as:as.value},()=>s.skills.some((skill)=>skill.name===as.value)
      ? "First confirm adoption in the app. Then allow each profile that uses this skill again; the app asks for a second confirmation."
      : "First confirm adoption in the app."));
    adopt.disabled=s.skillView?.name!==v.name || s.skillView?.digest!==v.digest;
    row.append(as,adopt); return row;
  }

  function clientCard(c: Client): HTMLElement {
    const card = h("div", "wm-card");
    card.dataset.client = c.identity;
    const head = h("div", "wm-row");
    head.append(h("span", "wm-grow wm-name wm-mono", c.identity === "page" ? "Kernel page" : c.identity));
    if (c.identity !== "page") head.append(btn("Forget", () => act("forget", { client: c.identity }, () => "", reloadClients)));
    card.append(head);
    if (!c.allowed.length) card.append(h("div", "wm-muted", "Allowed nothing."));
    for (const a of c.allowed) {
      const row = h("div", "wm-row");
      row.dataset.allowed = a.profile;
      row.append(h("span", "wm-grow", `${a.profile} `), h("span", "wm-muted wm-mono", short(a.digest)), chip(a.standing, a.standing !== "current"),
        btn("Withdraw", () => act("withdraw", { client: c.identity, profile: a.profile },
          (n) => (typeof n === "number" && n > 0 ? `${n} stopping` : "Withdrawn"), reloadClients)));
      card.append(row);
    }
    if (c.asking.length) card.append(h("div", "wm-muted", `Open questions: ${c.asking.join(", ")}`));
    if (s.profiles.length) {
      const row = h("div", "wm-row");
      const sel = h("select", "wm-allow-pick"); sel.setAttribute("aria-label", c.identity === "page" ? "Allow the agent console to use" : `Allow ${c.identity} to use`);
      for (const p of s.profiles) { const o = h("option", "", p.name); o.value = p.name; sel.append(o); }
      sel.value = s.allowPick[c.identity] ?? s.profiles[0].name;
      sel.addEventListener("change", () => { s.allowPick[c.identity] = sel.value; });
      row.append(sel, btn("Allow", () => act("allow", { client: c.identity, profile: sel.value }, confirmInApp)));
      card.append(row);
    }
    return card;
  }
  async function reloadClients() {
    const mine = ++run;
    const clients = await loadClients();
    if (mine === run && !dead) s.clients = clients;
  }

  function draw() {
    if (dead) return;
    const page = h("div", "wm-page");
    const head = h("div", "wm-head", h("h1", "", "Profiles"));
    if (s.phase === "open") head.append(h("div", "", btn("Refresh", () => { void loadAll(); }), " ", btn("Close", close)));
    page.append(head);

    const note = h("div", s.notice || s.refusals.length ? `wm-notice${s.error ? " wm-error" : ""}` : "");
    note.setAttribute("role", "status");
    if (s.notice) note.append(s.notice);
    if (s.refusals.length) {
      const ul = h("ul", "wm-refusals");
      for (const r of s.refusals) ul.append(h("li", "", `${r.field}: ${r.reason}`));
      note.append(ul);
    }
    page.append(note);

    if (s.phase === "closed") {
      page.append(h("div", "wm-card", h("p", "", "The manager reads nothing until you open it in the app."), btn("Open", () => { void open(); }, "wm-primary")));
    } else if (s.phase === "waiting") {
      page.append(h("div", "wm-card", h("p", "wm-muted", "Pairing code"), h("div", "wm-code", s.code),
        h("p", "", `Grant only the app question that shows the code ${s.code}.`)));
    } else {
      const note2 = h("p", "wm-muted", "Every change waits for your answer in the app.");
      page.append(note2);
      page.append(h("h2", "", "Stored profiles"));
      const ul = h("ul", "wm-card"); ul.style.listStyle = "none"; ul.style.margin = "12px 0 0";
      if (!s.profiles.length) ul.append(h("li", "wm-muted", "No stored profiles."));
      for (const p of s.profiles) ul.append(profileRow(p));
      page.append(ul, btn("New profile", () => { s.selected = ""; s.editName = ""; s.editText = ""; draw(); }), editor());
      page.append(h("h2", "", "Offers"));
      const ol = h("ul", "wm-card"); ol.style.listStyle = "none"; ol.style.margin = "12px 0 0";
      if (!s.offers.length) ol.append(h("li", "wm-muted", s.offersFailed ? "Offers could not be loaded." : "No offers."));
      for (const o of s.offers) ol.append(offerRow(o));
      page.append(ol);
      if (s.offerView) page.append(h("div", "wm-card", h("div", "wm-muted", `Offer ${s.offerView.name}`), h("pre", "wm-offer-text", s.offerView.text)));
      page.append(h("h2","","Stored skills"));
      const sl=h("ul","wm-card"); sl.style.listStyle="none";
      if(!s.skills.length) sl.append(h("li","wm-muted","No stored skills."));
      for(const skill of s.skills) sl.append(skillRow(skill)); page.append(sl);
      page.append(h("h2","","Skill offers"));
      const sol=h("ul","wm-card"); sol.style.listStyle="none";
      if(!s.skillOffers.length) sol.append(h("li","wm-muted",s.skillOffersFailed?"Skill offers could not be loaded.":"No skill offers."));
      for(const offer of s.skillOffers) sol.append(skillOfferRow(offer)); page.append(sol);
      if(s.skillView) { const view=h("div","wm-card",h("div","wm-muted",`Skill offer ${s.skillView.name}`));
        for(const file of s.skillView.record.files) view.append(h("div","wm-mono",file.path),h("pre","wm-offer-text",file.content)); page.append(view); }
      page.append(h("h2", "", "Clients"));
      if (!s.clients.length) page.append(h("div", "wm-muted", "No clients yet."));
      for (const c of s.clients) page.append(clientCard(c));
    }
    root.replaceChildren(page);
  }

  async function close() {
    try { await call("close", {}); } catch (e) { if (!(e instanceof Failure && e.kind === "not-owner")) { fail(e); draw(); return; } }
    backToClosed(""); draw();
  }

  draw();
  return { destroy() { dead = true; clearTimeout(timer); } };
}
