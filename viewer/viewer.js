"use strict";
const $ = id => document.getElementById(id);
const data = JSON.parse($("facts").textContent);
const number = n => n == null ? "—" : n.toLocaleString("en-US", {maximumFractionDigits: 2});
const textOrder = (a, b) => a < b ? -1 : a > b ? 1 : 0;
function element(tag, text, cls) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (cls) node.className = cls;
  return node;
}
function button(label, action, cls) {
  const node = element("button", label, cls);
  node.onclick = action;
  return node;
}
function groups(items, key) {
  const buckets = new Map();
  for (const item of items) {
    const label = key(item);
    if (!buckets.has(label)) buckets.set(label, []);
    buckets.get(label).push(item);
  }
  return buckets;
}

class Treemap {
  constructor(bodies, width, height) {
    this.tiles = [];
    this.regions = [];
    this.partition(bodies.filter(b => b.expressions > 0), {x:0, y:0, w:width, h:height}, 0);
  }
  partition(items, box, level) {
    if (!items.length) return;
    const children = level === items[0].hierarchy.length
      ? items.map(b => ({key:b.id, weight:b.expressions, body:b}))
      : [...groups(items, b => b.hierarchy[level])].map(([key, members]) => ({
          key, weight:members.reduce((n,b) => n + b.expressions, 0), members
        }));
    children.sort((a,b) => b.weight - a.weight || textOrder(a.key,b.key));
    for (const [child, rect] of this.squarify(children, box)) {
      if (child.body) this.tiles.push({...rect, body:child.body});
      else {
        this.partition(child.members, rect, level + 1);
        this.regions.push({...rect, level, name:child.members[0].crate});
      }
    }
  }
  *squarify(nodes, {x,y,w,h}) {
    const area = w * h / nodes.reduce((sum,n) => sum + n.weight,0);
    let start = 0;
    while (start < nodes.length) {
      const vertical = w >= h, side = vertical ? h : w;
      const largest = nodes[start].weight * area;
      let sum = 0, worst = Infinity, end = start;
      while (end < nodes.length) {
        const next = nodes[end].weight * area, combined = sum + next;
        const ratio = Math.max(side*side*largest/(combined*combined), combined*combined/(side*side*next));
        if (ratio > worst && end > start) break;
        sum = combined;
        worst = ratio;
        end++;
      }
      const thickness = sum / side;
      let pos = 0;
      for (let i = start; i < end; i++) {
        const length = nodes[i].weight * area / thickness;
        yield [nodes[i], vertical
          ? {x,y:y+pos,w:thickness,h:length}
          : {x:x+pos,y,w:length,h:thickness}];
        pos += length;
      }
      if (vertical) { x += thickness; w -= thickness; }
      else { y += thickness; h -= thickness; }
      start = end;
    }
  }
  hit(x,y) {
    return this.tiles.find(t => x>=t.x && x<t.x+t.w && y>=t.y && y<t.y+t.h)?.body;
  }
}

class ColorScale {
  constructor(bodies, spec) {
    this.spec = spec;
    this.locality = $("locality").value;
    this.rate = $("rate").checked && !$("rate").disabled;
    this.units = this.rate ? spec.unit + " per 100 expr." : spec.unit;
    this.scope = $("scope").value;
    this.scale = $("scale").value;
    this.colors = new Map();
    this.maxima = new Map();
    for (const bucket of groups(bodies,b => b[this.scope]).values()) {
      const values = bucket.map(b => this.value(b)).filter(x => x != null).sort((a,b) => a-b);
      const max = values.at(-1);
      const ranks = new Map(values.map((v,i) => [v,values.length === 1 ? 1 : i/(values.length-1)]));
      for (const b of bucket) {
        const v = this.value(b);
        this.maxima.set(b.id,max);
        if (v != null) {
          const t = !v ? 0 : this.scale==="sqrt" ? Math.sqrt(v/max)
            : this.scale==="log" ? Math.log1p(v)/Math.log1p(max)
            : this.scale==="percentile" ? ranks.get(v) : v/max;
          this.colors.set(b.id,this.ramp(t));
        }
      }
    }
  }
  calls(b, key = this.spec.metric) {
    return b.locality[key]?.[this.locality];
  }
  raw(b, key = this.spec.metric) {
    const calls = this.calls(b, key);
    return calls ? calls.value : b.values[key];
  }
  partial(b) {
    const calls = this.calls(b);
    return calls ? calls.status === "partial" : b.partial.includes(this.spec.metric);
  }
  value(b) {
    const v = this.raw(b);
    return this.rate ? (v == null || !b.expressions ? null : 100*v/b.expressions) : v;
  }
  label(b) {
    return number(this.value(b)) + (this.partial(b) ? "*" : "");
  }
  ramp(t) {
    const stops = [[105,210,223],[255,241,171],[255,134,70]];
    const i = t < .5 ? 0 : 1;
    return "rgb(" + stops[i].map((c,j) => Math.round(c+(2*t-i)*(stops[i+1][j]-c))).join(",") + ")";
  }
  legend(items) {
    const node = $("legend");
    node.replaceChildren();
    const high = this.scope === "workspace" ? number(this.maxima.get(items[0]?.id)) :
      "max per " + $("scope").selectedOptions[0].textContent.toLowerCase();
    node.append("0",element("span",null,"ramp"),high+" · "+this.units);
    if (items.some(b => this.value(b)==null)) {
      const tag = element("span","Unavailable");
      tag.prepend(element("i",null,"chip missing"));
      node.append(tag);
    }
    if (items.some(b => this.partial(b))) node.append("* Partial");
    if (items.length && this.calls(items[0])) {
      let local = 0, counted = 0, excluded = 0;
      for (const b of items) {
        const m = this.calls(b);
        local += m.numerator;
        counted += m.denominator;
        excluded += m.excluded;
      }
      const rate = counted ? number(100*local/counted)+"%" : "—";
      const total = element("span",rate+" · "+number(local)+"/"+number(counted)+" local · "+number(excluded)+" excluded");
      total.id = "locality-total";
      node.append(total);
    }
  }
}

class Inspector {
  constructor(view) { this.view = view; }
  source(site, label) {
    const file = site.file, line = site.line;
    const text = label || file + ":" + line;
    if (Object.hasOwn(data.sources, file)) {
      return button(text, () => {
        $("filename").textContent = file + ":" + line;
        const lines = data.sources[file].split("\n");
        $("code").replaceChildren(...lines.map((s,i) =>
          element("span", String(i+1).padStart(5)+"   "+s, i+1===line ? "current" : "")));
        $("source").showModal();
        $("code").querySelector(".current")?.scrollIntoView({block:"center"});
      }, "link");
    }
    if (data.sourceBase && !file.split("/").includes("..")) {
      const link = element("a",text);
      link.href = data.sourceBase.replace(/\/$/,"")+"/"+file.split("/").map(encodeURIComponent).join("/")+"#L"+line;
      link.target = "_blank";
      link.rel = "noopener noreferrer";
      return link;
    }
    return element("span",text + (label ? " · "+file+":"+line : ""),"quiet");
  }
  section(label, rows, open, render) {
    if (!rows.length) return;
    const group = element("details");
    group.open = open;
    group.append(element("summary",label+" · "+number(rows.length)));
    const fill = () => {
      if (!group.open || group.childElementCount>1) return;
      for (const row of rows) group.append(render(row));
    };
    group.ontoggle = fill;
    fill();
    this.root.append(group);
  }
  relationships(body) {
    const view = this.view;
    const select = element("select");
    select.id = "field";
    select.setAttribute("aria-label","Shared field");
    select.add(new Option("Any field · "+body.fields.length,""));
    for (const f of body.fields) select.add(new Option(f.field,f.field_id));
    select.value = view.field;
    select.onchange = () => { view.field = select.value; view.refresh(); };
    this.root.append(element("p","Pink · selected    /    White · shared field"),select);
    const matches = [...view.peers].sort((a,b) => b[1].length-a[1].length || textOrder(a[0].id,b[0].id));
    this.root.append(element("p",number(matches.length)+" matching functions in this view"));
    for (const [other,fields] of matches) {
      const row = element("div",null,"peer");
      row.append(button(other.name,() => view.pin(other),"link"),
        element("p", fields.length+" shared · "+fields.map(f => f.field).join(", ")));
      this.root.append(row);
    }
  }
  show(body) {
    this.root = $("inspector");
    this.root.replaceChildren();
    const v = this.view;
    if (!body) {
      this.root.append(element("div","Inspect a function","eyebrow"),
        element("h2","Follow the data"),
        element("p","Hover to preview. Click a rectangle or a ranked symbol to pin its evidence. Double-click the map to focus on a file."),
        element("p","Color shows "+v.metric.label+". "+v.metric.description),
        element("p",data.rustc+" · "+(data.binary || "No linked binary")));
      return;
    }
    const key = v.metric.metric;
    this.root.append(element("div",body.module,"eyebrow"),
                     element("h2",body.name),this.source(body));
    const actions = element("div",null,"actions");
    const shared = button("Shared fields",()=>{v.shared=!v.shared; v.field=""; v.refresh();},v.shared?"active":"");
    shared.id = "share";
    shared.disabled = body.fields.length===0;
    actions.append(shared,button(v.file?"Clear file":"Zoom to file",()=>v.zoom(v.file ? null : body.file)));
    this.root.append(actions);
    const score = element("div",null,"readout");
    score.append(element("strong",v.color.label(body)+" "+(v.color.units || "")),
       element("small",number(body.expressions)+" expressions · "+body.fields.length+" fields · "+body.calls.length+" calls"));
    const calls = v.color.calls(body);
    if (calls) {
      score.append(element("p",number(calls.numerator)+"/"+number(calls.denominator)+" local · "+number(calls.excluded)+" excluded"));
      if (calls.reason) score.append(element("p",calls.reason));
    } else if (v.color.partial(body)) score.append(element("p","* Partial measurement. Some contributions are unknown."));
    if (v.metric.estimate) score.append(element("p","Static estimate · "+v.metric.description));
    this.root.append(score);
    if (v.shared) this.relationships(body);
    const items = body.events.filter(e => v.metric.events.includes(e.kind) ||
      (key==="branches" && e.kind==="branch"));
    this.section("Evidence",items,true,e => {
      const item = element("div",null,"item");
      item.append(this.source(e,"L"+e.line), "  "+e.kind+" · "+e.detail+
        (e.depth ? " · depth "+e.depth : "") + (Object.hasOwn(e,"bytes") ? " · "+number(e.bytes)+" B" : ""));
      return item;
    });
    this.section("Clone sites",body.clones,key.startsWith("clone"),c => {
      const item = element("div",null,"item");
      item.append(this.source(c,"L"+c.line), "  "+c.receiver+(c.known_copy?" · Copy":""));
      return item;
    });
    this.section("Monomorphizations",body.instances,["machine-code-size","monomorphizations"].includes(key),i =>
      element("div",i.instance+"\n"+(i.linked_bytes==null?"Unmatched":number(i.linked_bytes)+" B · matched"),"item"));
    this.section("Fields",body.fields,key==="fields",f => {
      const item = element("div",f.field+" ","item");
      for (const site of f.sites) item.append(this.source(site," L"+site.line));
      return item;
    });
    this.section("Calls",body.calls,["calls","dynamic-dispatch","module-locality","file-locality"].includes(key),c => {
      const item = element("div",null,"item"), target = v.byId.get(c.target);
      item.append(this.source(c,"L"+c.line)," ",target ? button(c.name,()=>v.follow(target),"link") : c.name,
        element("p",c.dispatch+(target ? " · "+target.file+":"+target.line : c.linked ? " · Outside export" : " · Body unavailable")));
      return item;
    });
    this.section("Macro expressions",Object.entries(body.macros),key==="macro-expressions",([m,n]) =>
      element("div",m+" · "+n,"item"));
    this.section("Measurements",data.metrics,false,m =>
      element("div",m.label+" · "+number(v.color.raw(body,m.metric))+" "+m.unit,"item"));
  }
}

class LocationFilters {
  constructor(onChange) {
    const crates = groups(data.bodies,b => b.crate_id);
    this.options("crate","All crates",[...crates].map(([id,items]) => ({id,name:items[0].crate})));
    if (data.selection) {
      $("selection").textContent = "Export · "+data.selection;
      $("selection").title = data.selection;
    }
    $("crate").onchange = () => this.update($("crate").value,"","");
    $("module").onchange = () => this.update($("crate").value,$("module").value,"");
    $("file").onchange = () => this.zoom($("file").value);
    $("home").onclick = () => this.update("","","");
    this.onChange = onChange;
  }
  options(key,all,entries) {
    const select = $(key);
    const names = groups(entries,e => e.name);
    entries.sort((a,b) => textOrder(a.name,b.name) || textOrder(a.id,b.id));
    const options = entries.map(({id,name,crateId}) => {
      const label = names.get(name).length > 1 ? name+" · "+(crateId || id) : name;
      return new Option(label,id);
    });
    select.replaceChildren(new Option(all,""),...options);
  }
  modules(items) {
    const entries = [];
    this.trees = new Map();
    for (const [id,bodies] of groups(items,b => b.module_id)) {
      const {module:path,crate_id:crateId} = bodies[0];
      entries.push({id,name:path});
      for (let i=path.indexOf("::"); i>=0; i=path.indexOf("::",i+2)) {
        const root = path.slice(0,i);
        const key = JSON.stringify([crateId,root]);
        this.trees.set(key,{id:key,name:root+" + submodules",crateId,root});
      }
    }
    return entries.concat([...this.trees.values()]);
  }
  inModule(body) {
    if (!this.tree) return !this.module || body.module_id===this.module;
    const {crateId,root} = this.tree;
    return body.crate_id===crateId && (body.module===root || body.module.startsWith(root+"::"));
  }
  update(crate,module,file) {
    if (crate!==this.crate) {
      this.crate = $("crate").value = crate;
      this.crateItems = data.bodies.filter(b => !crate || b.crate_id===crate);
      this.options("module","All modules",this.modules(this.crateItems));
      this.module = null;
    }
    if (module!==this.module) {
      this.module = $("module").value = module;
      this.tree = this.trees.get(module);
      this.moduleItems = this.crateItems.filter(b => this.inModule(b));
      const paths = new Set(this.moduleItems.map(b => b.file));
      this.options("file","All files",[...paths].map(path => ({id:path,name:path})));
    }
    $("file").value = file;
    for (const key of ["crate","module","file"]) {
      const select = $(key);
      select.title = select.selectedOptions[0].textContent;
      select.classList.toggle("active",!!select.value);
    }
    $("home").disabled = !(crate || module || file);
    this.items = this.moduleItems.filter(b => !file || b.file===file);
    $("search").value = "";
    this.onChange();
  }
  zoom(file) {
    this.update(this.crate,this.module,file || "");
  }
  reveal(body) {
    this.update(this.crate===body.crate_id ? this.crate : "",
      this.inModule(body) ? this.module : "",
      $("file").value===body.file ? body.file : "");
  }
}

class WorkspaceView {
  constructor() {
    this.canvas = $("map");
    this.ctx = this.canvas.getContext("2d");
    this.inspector = new Inspector(this);
    this.byId = new Map(data.bodies.map(b => [b.id,b]));
    for (const m of data.metrics) $("metric").add(new Option(m.label,m.metric));
    $("metric").value = "clone-sites";
    $("locality").value = data.locality;
    this.filters = new LocationFilters(() => this.populate());
    this.selected = null;
    this.shared = false;
    this.field = "";
    for (const id of ["metric","rate","scope","scale","locality"]) $(id).onchange = () => this.refresh();
    $("exclude").onchange = () => this.populate();
    $("search").oninput = () => this.symbols();
    $("close").onclick = () => $("source").close();
    this.canvas.onmousemove = e => this.preview(e);
    this.canvas.onmouseleave = () => { $("tip").hidden=true; };
    this.canvas.onclick = e => this.pin(this.layout.hit(e.offsetX,e.offsetY) || null);
    this.canvas.ondblclick = e => {
      const b = this.layout.hit(e.offsetX,e.offsetY);
      if (b) this.zoom(b.file);
    };
    this.filters.update("","","");
    new ResizeObserver(()=>this.resize()).observe(this.canvas);
  }
  get file() { return $("file").value; }
  zoom(file) { this.filters.zoom(file); }
  follow(body) {
    if (body.macroOnly) $("exclude").checked = false;
    this.filters.reveal(body);
    this.pin(body);
  }
  pin(body) {
    this.selected = body;
    this.shared = false;
    this.field = "";
    $("tip").hidden = true;
    $("inspector").scrollTop = 0;
    this.refresh();
  }
  populate() {
    this.items = this.filters.items.filter(b => !$("exclude").checked || !b.macroOnly);
    if (!this.items.includes(this.selected)) {
      this.selected = null;
      this.shared = false;
      this.field = "";
    }
    const size = this.items.reduce((n,b) => n+b.expressions,0);
    $("population").textContent = number(this.items.length)+(this.items.length===1?" function · ":" functions · ")+number(size)+" expressions";
    this.layout = null;
    this.refresh();
    this.resize();
  }
  resize() {
    const w=this.canvas.clientWidth, h=this.canvas.clientHeight;
    if (!w || !h) return;
    const ratio = window.devicePixelRatio || 1;
    this.canvas.width = Math.round(w*ratio);
    this.canvas.height = Math.round(h*ratio);
    this.ctx.setTransform(ratio,0,0,ratio,0,0);
    this.layout = new Treemap(this.items,w,h);
    this.paint();
  }
  refresh() {
    this.metric = data.metrics.find(m=>m.metric===$("metric").value);
    $("locality-control").hidden = !["module-locality","file-locality"].includes(this.metric.metric);
    $("tip").hidden = true;
    $("rate").disabled = !this.metric.supports_rate;
    this.color = new ColorScale(this.items,this.metric);
    this.color.legend(this.items);
    this.peers = new Map();
    if (this.shared && this.selected) {
      const ids = new Set(this.selected.fields.filter(f => !this.field || this.field===f.field_id).map(f=>f.field_id));
      for (const b of this.items) {
        if (b===this.selected) continue;
        const overlap = b.fields.filter(f => ids.has(f.field_id));
        if (overlap.length) this.peers.set(b,overlap);
      }
    }
    this.symbols();
    this.inspector.show(this.selected);
    this.paint();
  }
  symbols() {
    const query = $("search").value.trim().toLowerCase();
    const matches = this.items.filter(b => !query || (b.name+" "+b.crate+" "+b.file).toLowerCase().includes(query));
    const val = b => this.color.value(b) ?? -1;
    matches.sort((a,b) => val(b)-val(a) || textOrder(a.name,b.name) || textOrder(a.id,b.id));
    $("hits").textContent = number(matches.length);
    const list = $("symbols");
    list.replaceChildren();
    let start=0;
    const batch = () => {
      const fragment = document.createDocumentFragment();
      for (const b of matches.slice(start,start+100)) {
        const row = button(null,()=>this.pin(b),"row"+(this.selected===b?" active":""));
        row.title = b.name+" · "+b.file+":"+b.line;
        row.append(element("span",b.name),element("span",this.color.label(b)));
        fragment.append(row);
      }
      start += 100;
      if (start < matches.length) {
        const more = button("Show more",()=>{more.remove(); batch();},"row");
        fragment.append(more);
      }
      list.append(fragment);
    };
    batch();
    list.scrollTop=0;
  }
  preview(e) {
    const body = this.layout.hit(e.offsetX,e.offsetY);
    const tip = $("tip");
    tip.hidden = !body;
    if (!body) return;
    tip.replaceChildren(element("strong",body.name),
      element("span",this.metric.label+" · "+this.color.label(body)+" "+this.color.units),
      element("div",body.file+":"+body.line+" · "+number(body.expressions)+" expr.","quiet"));
    tip.style.left = Math.max(0,Math.min(e.offsetX+14,this.canvas.clientWidth-tip.offsetWidth-5))+"px";
    tip.style.top = Math.max(0,Math.min(e.offsetY+14,this.canvas.clientHeight-tip.offsetHeight-5))+"px";
  }
  paint() {
    if (!this.layout) return;
    const ctx = this.ctx, tiles = this.layout.tiles;
    ctx.clearRect(0,0,this.canvas.width,this.canvas.height);
    ctx.font = '11px "DejaVu Sans Mono", monospace';
    const tags = this.layout.regions.filter(r => !r.level && r.h>35 && r.w>55)
      .map(r => ({...r,tagWidth:Math.min(ctx.measureText(r.name).width+16,r.w)}));
    ctx.textBaseline = "middle";
    for (const t of tiles) {
      const {body:b,x,y,w,h} = t;
      const color = this.color.colors.get(b.id);
      const dim = this.shared && b!==this.selected && !this.peers.has(b);
      ctx.globalAlpha = dim ? .16 : 1;
      ctx.fillStyle = color || "#344656";
      const gap = Math.min(.35,w*.06,h*.06);
      ctx.fillRect(x+gap,y+gap,w-2*gap,h-2*gap);
      ctx.strokeStyle = "#0d151e90";
      ctx.lineWidth = Math.min(.9,w*.1,h*.1);
      ctx.strokeRect(x,y,w,h);
      if (!color) {
        ctx.save();
        ctx.beginPath(); ctx.rect(x+gap,y+gap,w-2*gap,h-2*gap); ctx.clip();
        ctx.strokeStyle = "#596a7c"; ctx.lineWidth = 1;
        ctx.beginPath();
        for (let d=0;d<w+h;d+=7) { ctx.moveTo(x+d,y); ctx.lineTo(x+d-h,y+h); }
        ctx.stroke(); ctx.restore();
      }
      if (w>48 && h>20 && !tags.some(r => y+h/2-14<r.y+20 && y>=r.y-.1 &&
          x>=r.x-.1 && x<r.x+r.tagWidth)) {
        const chars = Math.floor((w-12)/7);
        const symbol = b.name.split("::").at(-1);
        const short = symbol.length>chars ? symbol.slice(0,chars-1)+"…" : symbol;
        ctx.fillStyle = color ? "#0c2933" : "#ffffff";
        ctx.fillText(short,x+6,y+h/2-(h>42?7:0),w-12);
        if (h>42) ctx.fillText(this.color.label(b),x+6,y+h/2+9,w-12);
      }
    }
    ctx.globalAlpha=1;
    for (const r of this.layout.regions) {
      ctx.strokeStyle = "#0d151e";
      ctx.lineWidth = Math.min([4,2,1.2][r.level],r.w/4,r.h/4);
      ctx.strokeRect(r.x,r.y,r.w,r.h);
    }
    for (const r of tags) {
      ctx.fillStyle="#0d151ef5";ctx.fillRect(r.x,r.y,r.tagWidth,20);
      ctx.fillStyle="#eff9ff";ctx.fillText(r.name,r.x+6,r.y+9,r.tagWidth-12);
    }
    for (const r of tiles) {
      const selected = r.body===this.selected;
      if (!selected && !this.peers.has(r.body)) continue;
      ctx.strokeStyle = selected ? "#ff5d92" : "#ffffff";
      ctx.lineWidth = selected ? 4 : 1.8;
      ctx.strokeRect(r.x,r.y,r.w,r.h);
      if (selected && Math.min(r.w,r.h)<6) {
        ctx.beginPath();ctx.arc(r.x+r.w/2,r.y+r.h/2,8,0,2*Math.PI);ctx.stroke();
      }
    }
    if (!tiles.length) {
      ctx.fillStyle = "#aac0d2";ctx.fillText("No functions in this scope",24,30);
    }
  }
}
const lensView = new WorkspaceView();
