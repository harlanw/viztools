const { JSDOM, VirtualConsole } = require("jsdom");
const { createCanvas } = require("@napi-rs/canvas");
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

function renderFixture() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "lens-viewer-"));
  try {
    const output = path.join(dir, "workspace.html");
    execFileSync("cargo", [
      "run", "--quiet", "--locked", "--offline", "-p", "lens-cli", "--",
      "render", "tests/workspace.lens", "--source-root", "tests/workspace", "-o", output
    ], {cwd: path.join(__dirname, "..")});
    return fs.readFileSync(output, "utf8");
  } finally {
    fs.rmSync(dir, {recursive:true, force:true});
  }
}

function load(html) {
  const errors = [];
  const canvas = createCanvas(1040, 710);
  const log = new VirtualConsole();
  log.on("jsdomError", error => errors.push(error));
  const {window} = new JSDOM(html, {
    runScripts:"dangerously", virtualConsole:log, beforeParse(w) {
      w.ResizeObserver = class { observe() {} };
      Object.defineProperties(w.HTMLCanvasElement.prototype,{
        clientWidth:{get:()=>canvas.width},clientHeight:{get:()=>canvas.height}
      });
      w.HTMLCanvasElement.prototype.getContext = kind => canvas.getContext(kind);
      w.HTMLDialogElement.prototype.showModal = function() { this.open = true; };
      w.HTMLDialogElement.prototype.close = function() { this.open = false; };
      w.Element.prototype.scrollIntoView = () => {};
    }
  });
  if (errors.length) throw errors[0];
  const view = window.eval("lensView");
  const get = id => window.document.getElementById(id);
  function change(id, value) {
    const input = get(id);
    if (typeof value === "boolean") input.checked = value;
    else input.value = value;
    input.onchange();
  }
  function pick(query) {
    const search = get("search");
    search.value = query;
    search.oninput();
    get("symbols").querySelector(".row").click();
  }
  function finish() {
    if (errors.length) throw errors[0];
    window.close();
  }
  return {view, get, change, pick, canvas, finish};
}

const example = fs.readFileSync(process.argv[2] || path.join(__dirname,"examples/lens.html"), "utf8");
{
  const {view, get, change, pick, finish} = load(example);
  assert.deepEqual(new Set(view.items.map(b => b.crate)),
    new Set(["lens", "lens_compiler", "lens_core", "lens_svg"]));
  assert.ok(view.items.some(b => b.crate==="lens" && b.values["machine-code-size"]>0));
  const all = view.items.length;
  assert.equal(view.layout.tiles.length,all);
  pick("Workspace::new");
  assert.equal(view.selected.name,"analysis::Workspace::new");
  change("crate",view.selected.crate_id);
  assert.ok(view.items.length<all && view.items.every(b => b.crate==="lens_core"));
  get("inspector").querySelector("button.link").click();
  assert.ok(get("source").open);
  assert.match(get("filename").textContent,/^crates\/lens-core\/src\/analysis\.rs:/);
  assert.match(get("code").querySelector(".current").textContent,/fn new\(/);
  get("close").click();
  get("home").click();
  assert.equal(view.items.length,all);
  finish();
}

const fixture = renderFixture();
{
  const {view, get, change, pick, canvas, finish} = load(fixture);
  const layout = view.layout;
  const size = view.items.reduce((n,b)=>n+b.expressions,0);
  const visible = view.items.filter(b=>!b.macroOnly).length;
  assert.equal(layout.tiles.length,view.items.length);
  for (const t of layout.tiles) {
    const fraction = t.w*t.h/(canvas.width*canvas.height);
    assert.ok(Math.abs(fraction-t.body.expressions/size) < 1e-9);
  }
  pick("main");
  const b = view.selected;
  get("share").click();
  assert.equal(view.peers.size,3);
  const read = [...view.peers.keys()].find(p=>p.name==="read");
  change("field",view.peers.get(read)[0].field_id);
  assert.equal(view.peers.size,1);
  assert.ok(view.peers.has(read));
  change("metric","machine-code-size");
  assert.equal(get("metric").selectedOptions[0].textContent,"Machine Code Size");
  assert.ok(get("legend").textContent.includes("bytes"));
  assert.ok(!get("legend").closest("footer").textContent.includes("Area"));
  assert.ok(view.color.value(b)>0);
  assert.equal(view.layout,layout);
  assert.equal(view.selected,b);
  assert.ok(view.items.some(body=>!view.color.colors.has(body.id)));
  const options = [...get("metric").options].map(o=>o.value);
  assert.ok(!options.includes("kind"));
  assert.ok(!options.includes("instances"));
  change("metric","monomorphizations");
  assert.equal(get("metric").selectedOptions[0].textContent,"Monomorphizations");
  assert.equal(view.layout,layout);
  change("exclude",true);
  assert.equal(view.items.length,visible);
  assert.equal(view.selected,b);
  get("share").click();
  pick("read");
  assert.equal(view.selected.name,"read");
  change("metric","clone-sites");
  change("rate",true);
  assert.equal(view.color.value(read),100/read.expressions);
  change("metric","branches");
  assert.ok(get("rate").disabled);
  pick("flow");
  assert.equal(view.color.value(view.selected),3);
  change("metric","max-branch-depth");
  assert.equal(view.color.value(view.selected),2);
  view.zoom(read.file);
  assert.ok(view.items.every(body=>body.file===read.file));
  get("home").click();
  assert.equal(view.items.length,visible);
  const t=view.layout.tiles.find(r=>r.body===b);
  const mouse={offsetX:t.x+t.w/2,offsetY:t.y+t.h/2};
  view.canvas.onmousemove(mouse);
  assert.ok(get("tip").textContent.includes(b.name));
  view.canvas.onclick(mouse);
  assert.equal(view.selected,b);
  finish();
}
{
  const {view,get,change,pick,finish}=load(fixture);
  change("metric","monomorphizations");
  pick("render");
  assert.equal(view.color.value(view.selected),2);
  assert.equal(get("inspector").querySelector("details[open] summary").textContent,"Monomorphizations · 2");
  assert.equal(get("inspector").querySelector(".eyebrow").textContent,"logic");
  change("metric","machine-code-size");
  assert.equal(view.color.value(view.selected),view.selected.instances.reduce((n,i)=>n+i.linked_bytes,0));
  assert.equal(get("inspector").querySelector("details[open] summary").textContent,"Monomorphizations · 2");
  change("metric","copy-volume");
  pick("buffer");
  assert.equal(view.color.value(view.selected),4096);
  get("inspector").querySelector("button.link").click();
  assert.ok(get("source").open);
  assert.ok(get("code").querySelector(".current").textContent.includes("fn buffer"));
  get("close").click();
  pick("duplicate");
  assert.equal(view.color.value(view.selected),null);
  change("scope","module_id");
  change("scale","percentile");
  change("metric","module-locality");
  assert.equal(get("metric").selectedOptions[0].textContent,"Call locality (module)");
  assert.equal(get("locality-control").hidden,false);
  assert.equal(get("locality").value,"workspace");
  assert.equal(get("locality-total").textContent,"70.83% · 17/24 local · 39 excluded");
  const layout=view.layout;
  pick("loops");
  const loops=view.selected;
  assert.equal(view.color.value(loops),100);
  assert.match(get("inspector").querySelector(".readout").textContent,/1\/1 local · 2 excluded/);
  change("locality","classified");
  assert.equal(view.selected,loops);
  assert.equal(view.layout,layout);
  assert.equal(view.color.value(loops),100/3);
  assert.equal(view.color.label(loops),"33.33");
  assert.equal(get("locality-total").textContent,"30.91% · 17/55 local · 8 excluded");
  assert.match(get("inspector").querySelector(".readout").textContent,/1\/3 local · 0 excluded/);
  change("metric","file-locality");
  assert.equal(view.color.value(loops),100);
  assert.equal(get("locality-total").textContent,"75% · 18/24 local · 39 excluded");
  change("locality","workspace");
  change("metric","module-locality");
  pick("locations");
  assert.equal(view.color.value(view.selected),50);
  change("metric","file-locality");
  assert.equal(get("metric").selectedOptions[0].textContent,"Call locality (files)");
  assert.equal(view.color.value(view.selected),75);
  change("metric","dynamic-dispatch");
  assert.equal(get("locality-control").hidden,true);
  assert.equal(get("locality-total"),null);
  assert.equal(view.color.value(view.selected),0);
  pick("calls_dyn");
  assert.equal(view.color.value(view.selected),100);
  pick("generic");
  assert.equal(view.color.value(view.selected),null);
  finish();
}
{
  const {view,get,change,pick,finish} = load(fixture);
  const all = view.items;
  const main = all.find(b => b.name==="main");
  const logic = all.filter(b => b.crate==="logic");
  const root = logic.find(b => b.name==="locations");
  const inline = logic.find(b => b.module==="logic::inline");
  const remote = logic.find(b => b.module==="logic::other");
  change("metric","module-locality");
  pick("main");
  get("share").click();
  change("crate",main.crate_id);
  assert.equal(view.peers.size,0);
  assert.equal(view.items.length,1);
  assert.equal(view.layout.tiles.length,1);
  assert.equal(get("hits").textContent,"1");
  assert.equal(get("file").options.length,2);
  assert.match(get("locality-total").textContent,/0\/5 local/);
  change("crate",root.crate_id);
  assert.equal(view.selected,null);
  assert.equal(get("search").value,"");
  assert.equal(view.items.length,logic.length);
  assert.ok(![...get("module").options].some(o => o.value===main.module_id));
  const tree = [...get("module").options].find(o => o.text==="logic + submodules");
  change("module",tree.value);
  assert.equal(view.items.length,logic.length);
  change("file",root.file);
  assert.ok(view.items.includes(inline));
  assert.ok(!view.items.includes(remote));
  change("module",root.module_id);
  assert.equal(get("file").value,"");
  assert.equal(get("file").options.length,2);
  assert.equal(view.items.length,logic.length-2);
  assert.ok(!view.items.includes(inline));
  assert.equal(view.color.value(root),50);
  change("scope","file");
  assert.equal(view.items.length,logic.length-2);
  view.zoom(root.file);
  view.follow(inline);
  assert.equal(get("module").value,"");
  assert.equal(view.file,root.file);
  assert.equal(view.selected,inline);
  view.follow(remote);
  assert.equal(view.file,"");
  assert.equal(get("crate").value,root.crate_id);
  view.follow(main);
  assert.equal(get("crate").value,"");
  change("module",inline.module_id);
  assert.equal(view.items.length,1);
  assert.equal(view.items[0],inline);
  view.zoom(inline.file);
  view.zoom(null);
  assert.equal(view.items.length,1);
  get("home").click();
  assert.equal(view.items.length,all.length);
  assert.equal(get("scope").value,"file");
  finish();
}
console.log("OK: geometry, hover, click, search, zoom, filters, peers, metrics, missing data and source lines");

if (process.argv[3]) {
  const {view, get, change, finish} = load(example);
  const w = get("map").ownerDocument.defaultView;
  const parser = new w.DOMParser();
  const layout = w.eval("new Treemap(lensView.items, 1544, 850)");
  const metrics = [...get("metric").options].map(o => o.value);
  for (const metric of metrics) {
    change("metric",metric);
    const xml = fs.readFileSync(path.join(process.argv[3],metric+".svg"),"utf8");
    const doc = parser.parseFromString(xml,"image/svg+xml");
    assert.ok(!doc.querySelector("parsererror"), metric);
    assert.equal(doc.documentElement.getAttribute("data-metric"),metric);
    const nodes = doc.querySelectorAll("g.tile");
    assert.equal(nodes.length,layout.tiles.length);
    layout.tiles.forEach(({body,x,y,w:width,h:height},i) => {
      const tile = nodes[i], rect = tile.querySelector("rect");
      assert.equal(tile.getAttribute("data-id"),body.id);
      for (const [key, value] of Object.entries({x,y,width,height})) {
        assert.ok(Math.abs(Number(rect.getAttribute(key))-value)<0.000051, metric+" "+key);
      }
      const color = view.color.colors.get(body.id);
      const expected = color ? "#"+color.match(/\d+/g).map(c=>Number(c).toString(16).padStart(2,"0")).join("")
                             : "url(#missing)";
      assert.equal(rect.getAttribute("fill"),expected);
      const raw = tile.getAttribute("data-value");
      assert.equal(raw==="" ? null : Number(raw),view.color.value(body));
    });
  }
  finish();
  console.log("OK: SVG geometry, values and colors match the canvas for "+metrics.length+" metrics");
}
