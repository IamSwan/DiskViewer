import assert from 'node:assert/strict';
import { test } from 'node:test';
import { diskNote, fullness, lastSeen, restName, size, unreadNote } from '../ui/format.js';

const GB = 1024 ** 3;
const TB = 1024 ** 4;

test('sizes have three significant digits and 1024-based units', () => {
  const cases = [
    [0, '0 B'],
    [999, '999 B'],
    [1000, '0.97 KB'],
    [1340, '1.30 KB'],
    [23506, '22.9 KB'],
    [86.25 * GB, '86.2 GB'],
    [640 * GB, '640 GB'],
    [999.99 * GB, '999 GB'],
    [1000 * GB, '0.97 TB'],
    [1.8125 * TB, '1.81 TB'],
    [2 * TB, '2 TB'],
    [20 * TB, '20 TB'],
    [1500 * TB, '1500 TB'],
  ];
  for (const [bytes, text] of cases) assert.equal(size(bytes), text);
});

test('the shown percentage decides whether a disk is almost full', () => {
  assert.deepEqual(fullness({ total: 1000, free: 106 }), { percent: 89, tight: false });
  assert.deepEqual(fullness({ total: 1000, free: 105 }), { percent: 90, tight: true });
  assert.deepEqual(fullness({ total: 1000, free: 0 }), { percent: 100, tight: true });
  assert.deepEqual(fullness({ total: 0, free: 0 }), { percent: 0, tight: false });
});

test('last seen counts calendar days', () => {
  const now = new Date(2026, 5, 15, 0, 30).getTime();
  assert.equal(lastSeen(new Date(2026, 5, 15, 0, 5).getTime(), now), 'Not connected, last seen today');
  assert.equal(lastSeen(new Date(2026, 5, 14, 23, 55).getTime(), now), 'Not connected, last seen yesterday');
  assert.equal(lastSeen(new Date(2026, 5, 3, 12).getTime(), now), 'Not connected, last seen 12 days ago');
  assert.equal(lastSeen(new Date(2026, 5, 15, 9).getTime(), now), 'Not connected, last seen today');
  assert.equal(lastSeen(null, now), 'Not connected');
});

test('disk note', () => {
  const disk = { connected: true, total: 2 * TB, free: 766 * GB, lastSeen: null };
  assert.equal(diskNote(disk), '766 GB free of 2 TB');
  assert.equal(diskNote({ ...disk, free: 97 * GB }), 'Almost full, 97 GB free of 2 TB');
  assert.equal(diskNote({ ...disk, connected: false, lastSeen: Date.now() }), 'Not connected, last seen today');
});

test('grouped items and unread space', () => {
  assert.equal(restName(1), '1 smaller item');
  assert.equal(restName(1204), '1,204 smaller items');
  assert.equal(unreadNote({ unread: 0, missing: 0 }), '');
  assert.equal(unreadNote({ unread: 1, missing: 0 }), '1 folder couldn’t be read, so the real size may be larger.');
  assert.equal(unreadNote({ unread: 0, missing: 38 * GB }), '38 GB isn’t shown here: Windows keeps some space for itself.');
  assert.equal(
    unreadNote({ unread: 14, missing: 38 * GB }),
    '38 GB isn’t shown here: 14 folders couldn’t be read, and Windows keeps some space for itself.',
  );
});
