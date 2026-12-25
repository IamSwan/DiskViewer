const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];
const DAY = 24 * 60 * 60 * 1000;

const count = (n, one, many) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;

// File Explorer cuts extra digits instead of rounding, and moves to the next unit at 1,000.
export function size(bytes) {
  let n = bytes;
  let unit = 0;
  while (n >= 1000 && unit < UNITS.length - 1) {
    n /= 1024;
    unit += 1;
  }
  const digits = n < 10 ? 2 : n < 100 ? 1 : 0;
  const cut = Math.floor(n * 10 ** digits) / 10 ** digits;
  return `${cut.toFixed(digits).replace(/\.0+$/, '')} ${UNITS[unit]}`;
}

// The 90% rule uses the rounded number, so the text and the color always agree.
export function fullness({ total, free }) {
  const percent = total > 0 ? Math.round(((total - free) / total) * 100) : 0;
  return { percent, tight: percent >= 90 };
}

export function lastSeen(time, now = Date.now()) {
  if (time === null) return 'Not connected';
  const midnight = (t) => new Date(t).setHours(0, 0, 0, 0);
  // Rounded because a day is 23 or 25 hours long when the clocks change.
  const days = Math.round((midnight(now) - midnight(time)) / DAY);
  const when = days < 1 ? 'today' : days === 1 ? 'yesterday' : `${days} days ago`;
  return `Not connected, last seen ${when}`;
}

export function diskNote(disk) {
  if (!disk.connected) return lastSeen(disk.lastSeen);
  const free = `${size(disk.free)} free of ${size(disk.total)}`;
  return fullness(disk).tight ? `Almost full, ${free}` : free;
}

export const restName = (n) => count(n, 'smaller item', 'smaller items');

export function unreadNote({ unread, missing }) {
  const folders = count(unread, 'folder', 'folders');
  if (missing > 0) {
    const why = unread > 0 ? `${folders} couldn’t be read, and ` : '';
    return `${size(missing)} isn’t shown here: ${why}Windows keeps some space for itself.`;
  }
  return unread > 0 ? `${folders} couldn’t be read, so the real size may be larger.` : '';
}
