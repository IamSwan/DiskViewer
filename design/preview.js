// Fake engine for preview.html. All disks, folders and sizes are invented.
// A folder is [name, GB] or [name, [children], { rest, unread }].
const GB = 1024 ** 3;
const MB = 1 / 1024;
const FIRST_SCAN = 24_000;
const RESCAN = 6_000;
const start = Date.now();

const DISKS = () => [
  { name: 'System', cap: 1024, free: 104, tree: [
    ['Home', [
      ['Downloads', [['Screen recordings', 71], ['Installers', 43], ['Zip archives', 34]]],
      ['Pictures', [['Photo library', 96], ['Screenshots', 12]]],
      ['Documents', 38], ['Desktop', 17]]],
    ['Developer', [['Docker images', 124], ['Repositories', 61], ['Package caches', 47]]],
    ['Applications', [['Games', 104], ['Creative apps', 46], ['Other apps', 29]]],
    ['App data', [['Caches', 58], ['Mail', 27], ['Messages', 22]]],
    ['Operating system', 74]] },
  { name: 'Projects', cap: 2048, tree: [
    ['Video', [['Raw footage', 558], ['Proxies', 121], ['Renders', 94]]],
    ['Audio', [['Sessions', 132], ['Sample libraries', 118]]],
    ['3D', [['Scenes', 87], ['Simulation cache', 66]]],
    ['Design files', 58]] },
  { name: 'Archive', cap: 4096, tree: [
    ['Photos', [['2021 to 2025', 517], ['2016 to 2020', 384], ['2026', 203]]],
    ['Backups', [['Computer backups', 812], ['Phone backups', 146]]],
    ['Finished projects', [['Films', 468], ['Client work', 171]]],
    ['Films and series', 296]] },
  { name: 'Travel', cap: 512, seen: start - 12 * 86_400_000, tree: [
    ['Camera imports', [['Card copies', 118], ['Selects', 26]]],
    ['Offline films', 74], ['Work copy', 41]] },
];

// Each state changes the disks above and may open a disk and folders in it.
const STATES = {
  main: () => ({}),
  // First scan of two disks: folders appear, grow and trade places for 24 seconds.
  scanning: (disks) => { disks[0].firstScan = disks[1].firstScan = true; return {}; },
  // Three levels deep, with grouped items and folders that couldn't be read.
  folder: (disks) => {
    disks[0].name = 'OS (C:)';
    disks[0].unread = 23;
    disks[0].tree[0] = ['Users', [['Sam', [
      ['Videos', [['Holidays', 86.2]]], ['Downloads', [['Installers', 43]]], ['AppData', [['Local', 31.7]]],
      ['Documents', [['Taxes', 12.9]]], ['disk-image-backup.vhdx', 9.31], ['notes.txt', 412 * MB],
    ], { rest: { count: 1204, size: 22.8 }, unread: 3 }]]];
    return { disk: 'OS (C:)', path: ['Users', 'Sam'] };
  },
  // The 12 days since it was seen, and its last scan.
  offline: () => ({ disk: 'Travel' }),
  // An empty disk, next to one with an empty folder and a folder of empty files.
  empty: (disks) => {
    disks.push({ name: 'USB (E:)', cap: 58, free: 58, tree: [] });
    disks[0].tree.push(['Empty folder', []], ['Empty files', [['a.txt', 0], ['b.txt', 0]]]);
    return { disk: 'USB (E:)' };
  },
  // Names that don't fit, and a path that wraps.
  long: (disks) => {
    const name = 'com.example.a-very-long-folder-name-that-keeps-going-' + 'and-going-'.repeat(12) + 'until-the-end';
    const deep = ['Projects', 'Client work 2026', 'Spring campaign', 'Deliverables', 'Final', 'Final (2)', name];
    disks[1].name = 'Backup of the old office computer from 2019 (D:)';
    disks[0].tree = deep.reduceRight((kids, n) => [[n, kids], [`${name}.mp4`, 12]], [['clip.mp4', 40]]);
    disks[0].tree.push(['<b>not bold</b> &amp; so on', 3], ['Hình ảnh gia đình', 2], ['家族の写真', 1]);
    return { path: deep.slice(0, 6) };
  },
  // Eight disks and a full page of 100 rows, for scrolling. The rest is larger than the largest row.
  many: (disks) => {
    for (const n of ['F', 'G', 'H', 'I']) disks.push({ ...disks[1], name: `Data (${n}:)` });
    disks[0].tree = Array.from({ length: 100 }, (_, i) => [`Folder ${i + 1}`, [['File', 6 / (i + 1)]]]);
    disks[0].rest = { count: 1, size: 9 };
    return {};
  },
  nodisks: (disks) => { disks.length = 0; return {}; },
  // The engine knows the disk but can't open it.
  unreadable: (disks) => { delete disks[0].tree; disks[3].tree = undefined; return {}; },
  // A folder that is gone after 3 seconds, while a scan runs.
  gone: (disks) => {
    disks[1].firstScan = true;
    setTimeout(() => disks[0].tree.shift(), 3000);
    return { path: ['Home', 'Downloads'] };
  },
  // The selected disk leaves the list after 3 seconds, while a scan runs.
  unplug: (disks) => {
    disks[0].firstScan = true;
    setTimeout(() => disks.splice(1, 1), 3000);
    return { disk: 'Projects', path: ['Video'] };
  },
};

const disks = DISKS();
const state = new URLSearchParams(location.search).get('state') ?? 'main';
const open = STATES[state](disks);

const sum = (v) => (Array.isArray(v) ? v.reduce((t, kid) => t + sum(kid[1]), 0) : v);
const elapsed = (disk) => Date.now() - (disk.rescan ?? start);
const firstScan = (disk) => Boolean(disk.firstScan) && elapsed(disk) < FIRST_SCAN;
const scanning = (disk) => firstScan(disk) || (disk.rescan > 0 && elapsed(disk) < RESCAN);

// How much of a file or folder a first scan has found: every file starts and grows at its own pace.
function found(disk, [name, value]) {
  if (Array.isArray(value)) return value.reduce((t, kid) => t + found(disk, kid), 0);
  if (!firstScan(disk)) return value;
  const seed = [...name].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 997, 7) / 997;
  const progress = (elapsed(disk) / FIRST_SCAN - seed * 0.5) / 0.5;
  return value * Math.min(1, Math.max(0, progress));
}

const COMMANDS = {
  list_disks: () => disks.map((d) => ({
    id: d.name,
    name: d.name,
    connected: !d.seen,
    scanning: scanning(d),
    total: d.cap * GB,
    free: (d.free ?? d.cap - sum(d.tree ?? [])) * GB,
    lastSeen: d.seen ?? null,
  })),
  open_folder: ({ disk: id, path }) => {
    const disk = disks.find((d) => d.name === id);
    let [kids, more] = [disk?.tree, disk];
    for (const name of path) [, kids, more] = kids?.find((kid) => kid[0] === name) ?? [];
    if (!Array.isArray(kids)) throw 'Unknown disk or folder';
    const items = kids
      .map((kid) => ({ name: kid[0], size: found(disk, kid) * GB, folder: Array.isArray(kid[1]) }))
      .filter((item) => item.size > 0 || !firstScan(disk))
      .sort((a, b) => b.size - a.size);
    const rest = more?.rest ? { ...more.rest, size: more.rest.size * GB } : null;
    const listed = items.reduce((t, item) => t + item.size, rest?.size ?? 0);
    const used = path.length ? listed : (disk.cap - (disk.free ?? disk.cap - sum(kids))) * GB;
    const complete = !firstScan(disk);
    const missing = path.length || !complete ? 0 : Math.max(0, used - listed);
    return { items, rest, total: used, unread: more?.unread ?? 0, missing, complete };
  },
  // Fails like a folder deleted since the scan would, so that the message can be seen.
  open_in_explorer: () => { throw 'This folder is no longer there.'; },
  start_scan: ({ disk: id }) => {
    const disk = disks.find((d) => d.name === id);
    if (!scanning(disk)) Object.assign(disk, { rescan: Date.now(), firstScan: false });
  },
};

window.__TAURI__ = {
  core: {
    invoke: async (command, args) => {
      await new Promise((done) => setTimeout(done, 5));
      return COMMANDS[command](args);
    },
  },
};

// Load the real page into this one, then click through to the folder this state shows.
const ui = new URL('../ui/', import.meta.url);
const page = new DOMParser().parseFromString(await (await fetch(new URL('index.html', ui))).text(), 'text/html');
const style = document.createElement('link');
style.rel = 'stylesheet';
style.href = new URL('style.css', ui);
document.head.append(style);
document.body.replaceWith(page.body);
await import(new URL('app.js', ui));

async function click(selector, name) {
  for (;;) {
    const button = [...document.querySelectorAll(selector)].find((b) => b.querySelector('.name').textContent === name);
    if (button) return button.click();
    await new Promise(requestAnimationFrame);
  }
}
if (open.disk) await click('.disk', open.disk);
for (const name of open.path ?? []) await click('button.row', name);
document.documentElement.dataset.ready = '';
