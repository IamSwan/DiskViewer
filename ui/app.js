import { diskNote, fullness, restName, size, unreadNote } from './format.js';

const POLL_MS = 500;
const SETTLE_MS = 1000;
const LAST_CRUMB = '#path .step:last-child .crumb';
const SELECTED_DISK = '.disk[aria-pressed="true"]';

const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
const contents = document.querySelector('.contents');

let wanted = { disk: null, path: [] }; // where the user asked to be
let shown = { disk: null, path: null }; // what is on screen
let focusNext = null;
let diskButtons = new Map(); // by disk id
let rows = new Map(); // by item name
const restRow = makeRow({ folder: false });

// Loading

let running = false;
let again = false;
let timer;

// Only one load runs at a time. A call during a load makes it start over with the newest wish.
async function sync() {
  if (running) {
    again = true;
    return;
  }
  running = true;
  clearTimeout(timer);
  let state;
  do {
    again = false;
    state = await load(wanted).catch(() => ({ disks: [], problem: 'The disks couldn’t be read.' }));
  } while (again);
  running = false;

  const unsorted = render(state);
  const growing = state.folder && !state.folder.complete && state.disk.connected;
  if (unsorted || growing || state.disks.some((d) => d.scanning)) timer = setTimeout(sync, POLL_MS);
}

async function load({ disk: id, path }) {
  const disks = await invoke('list_disks');
  const disk = disks.find((d) => d.id === id) ?? disks[0];
  if (!disk) return { disks, problem: 'No disks found.' };
  let at = disk.id === id ? path : [];
  for (;;) {
    try {
      return { disks, disk, path: at, folder: await invoke('open_folder', { disk: disk.id, path: at }) };
    } catch {
      if (at.length === 0) return { disks, disk, path: at };
      at = at.slice(0, -1);
    }
  }
}

function go(disk, path, focus) {
  wanted = { disk, path };
  focusNext = focus;
  sync();
}

// Drawing

function el(tag, className, ...children) {
  const node = document.createElement(tag);
  node.className = className;
  if (tag === 'button') node.type = 'button';
  node.append(...children);
  return node;
}

function setText(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

// Makes `list` hold exactly `nodes`, in order. moveBefore keeps focus, hover and transitions alive.
function arrange(list, nodes) {
  const keep = new Set(nodes);
  for (const node of [...list.children]) if (!keep.has(node)) node.remove();
  let next = list.firstElementChild;
  for (const node of nodes) {
    if (node === next) next = next.nextElementSibling;
    else if (node.parentNode === list && list.moveBefore) list.moveBefore(node, next);
    else list.insertBefore(node, next);
  }
}

function render({ disks, disk = null, path = [], folder, problem }) {
  const hadFocus = document.activeElement !== document.body;
  const moved = disk?.id !== shown.disk || JSON.stringify(path) !== JSON.stringify(shown.path);
  wanted = shown = { disk: disk?.id ?? null, path };

  renderDisks(disks);
  if (moved) {
    renderPath(disk, path);
    rows = new Map();
  }
  const top = path.length === 0;
  const used = folder ? folder.total : disk && disk.total - disk.free;
  setText($('total'), disk ? `${size(used)} used` : '');
  renderActions(disk);
  contents.classList.toggle('scanning', Boolean(disk?.scanning));
  const unsorted = renderRows(folder);
  const note = problem ?? folderNote(disk, folder, top);
  setText($('note'), note);
  $('note').hidden = !note;
  if (moved) contents.scrollTop = 0;

  // A drawn-over element drops keyboard focus on the page itself, so put it somewhere sensible.
  if (focusNext) document.querySelector(focusNext)?.focus();
  else if (hadFocus && document.activeElement === document.body) {
    document.querySelector(LAST_CRUMB)?.focus({ preventScroll: true });
  }
  focusNext = null;
  return unsorted;
}

function folderNote(disk, folder, top) {
  if (!folder) {
    if (disk.scanning) return 'Sizes appear here as they are found.';
    return disk.connected ? 'This disk couldn’t be read.' : 'This disk has no finished scan to show.';
  }
  if (!folder.complete) return folder.items.length ? '' : 'Sizes appear here as they are found.';
  if (folder.items.length || folder.unread || folder.missing) return unreadNote(folder);
  return top ? 'This disk is empty.' : 'This folder is empty.';
}

function renderDisks(disks) {
  diskButtons = new Map(disks.map((d) => [d.id, diskButtons.get(d.id) ?? makeDisk(d.id)]));
  arrange($('disk-list'), [...diskButtons.values()]);
  for (const disk of disks) {
    const button = diskButtons.get(disk.id);
    const { percent, tight } = fullness(disk);
    setText(button.querySelector('.name'), disk.name);
    setText(button.querySelector('.disk-pct'), `${percent}%`);
    setText(button.querySelector('.disk-note'), diskNote(disk));
    button.querySelector('.disk-fill').style.width = `${percent}%`;
    button.classList.toggle('tight', tight);
    button.setAttribute('aria-pressed', disk.id === shown.disk);
  }
}

function makeDisk(id) {
  const button = el('button', 'disk',
    el('span', 'disk-head', el('span', 'name'), el('span', 'disk-pct')),
    el('span', 'disk-track', el('span', 'disk-fill')),
    el('span', 'disk-note'));
  button.onclick = () => go(id, [], SELECTED_DISK);
  return button;
}

function renderPath(disk, path) {
  const names = disk ? [disk.name, ...path] : [];
  $('path').replaceChildren(...names.map((name, depth) => {
    const crumb = el('button', 'crumb name', name);
    crumb.onclick = () => go(shown.disk, path.slice(0, depth), LAST_CRUMB);
    const step = el('span', 'step', crumb);
    if (depth < names.length - 1) {
      const slash = el('span', 'slash', '/');
      slash.setAttribute('aria-hidden', 'true');
      step.append(slash);
    }
    return step;
  }));
}

function renderActions(disk) {
  const [button, explorer] = [$('refresh'), $('explorer')];
  button.hidden = explorer.hidden = !disk;
  if (!disk) return;
  setText(button, disk.scanning ? 'Scanning' : 'Refresh');
  // Not the disabled attribute: that would take keyboard focus away right after pressing it.
  button.setAttribute('aria-disabled', disk.scanning || !disk.connected);
  button.title = disk.connected ? '' : 'Connect this disk to scan it again';
  explorer.setAttribute('aria-disabled', !disk.connected);
  explorer.title = disk.connected ? '' : 'Connect this disk to open it in Explorer';
}

function makeRow({ name, folder }) {
  const head = el('span', 'row-head', el('span', 'name'));
  if (folder) head.append($('chevron').content.cloneNode(true));
  head.append(el('span', 'row-size'));
  const row = el(folder ? 'button' : 'div', 'row', head, el('span', 'row-track', el('span', 'row-bar')));
  // The second click of a double-click would open whatever folder came under the pointer.
  row.onclick = (e) => folder && e.detail < 2 && go(shown.disk, [...shown.path, name], LAST_CRUMB);
  const item = el('li', '', row);
  item.folder = folder;
  return item;
}

function fillRow(row, name, bytes, largest) {
  setText(row.querySelector('.name'), name);
  setText(row.querySelector('.row-size'), size(bytes));
  const share = Math.min(100, (bytes / largest) * 100);
  row.querySelector('.row-bar').style.width = bytes > 0 ? `max(2px, ${share}%)` : '0';
}

// Returns true when the rows are not in their final order yet, see steady().
function renderRows(folder) {
  const items = steady(folder?.items ?? []);
  rows = new Map(items.map((item) => {
    const row = rows.get(item.name);
    return [item.name, row?.folder === item.folder ? row : makeRow(item)];
  }));
  const rest = folder?.rest;
  arrange($('rows'), rest ? [...rows.values(), restRow] : [...rows.values()]);

  const largest = folder?.items[0]?.size;
  for (const { name, size: bytes } of items) fillRow(rows.get(name), name, bytes, largest);
  if (rest) fillRow(restRow, restName(rest.count), rest.size, largest);
  return items.some((item, i) => item !== folder.items[i]);
}

let pointerMoved = -Infinity;
let pointerDown = false;
$('rows').addEventListener('pointermove', () => { pointerMoved = performance.now(); });
$('rows').addEventListener('pointerdown', () => { pointerDown = true; });
for (const type of ['pointerup', 'pointercancel']) {
  window.addEventListener(type, () => { pointerDown = false; });
}

// While the user is aiming at a row, keep the order on screen so the click can't hit another one.
function steady(items) {
  if (!pointerDown && performance.now() - pointerMoved > SETTLE_MS) return items;
  const place = new Map([...rows.keys()].map((name, i) => [name, i]));
  const at = (item) => place.get(item.name) ?? place.size;
  return items.toSorted((a, b) => at(a) - at(b));
}

// Input

$('refresh').onclick = async () => {
  if ($('refresh').getAttribute('aria-disabled') === 'true') return;
  await invoke('start_scan', { disk: shown.disk }).catch(() => {}); // sync shows what is true now
  sync();
};

$('explorer').onclick = async () => {
  if ($('explorer').getAttribute('aria-disabled') === 'true') return;
  try {
    await invoke('open_in_explorer', shown);
  } catch (problem) {
    setText($('note'), problem);
    $('note').hidden = false;
  }
};

window.addEventListener('keydown', (e) => {
  if (e.key !== 'Backspace' && !(e.altKey && e.key === 'ArrowLeft')) return;
  e.preventDefault();
  if (wanted.path.length > 0) go(wanted.disk, wanted.path.slice(0, -1), LAST_CRUMB);
});

// Only names that are cut off need a tooltip.
document.addEventListener('pointerover', (e) => {
  const name = e.target.closest('.name');
  if (name) name.title = name.scrollWidth > name.clientWidth ? name.textContent : '';
});

document.addEventListener('contextmenu', (e) => e.preventDefault());
window.addEventListener('focus', sync);
sync();
