// The spreadsheet: one row per QSO, one column per field name in the file (§9).
//
// Only the rows on screen exist. Their cells are fetched a page at a time and kept until
// the log changes. Selection is whole rows, which is what every command here acts on.

import { $, invoke, make } from "./common.js";

const ROW = 20;
const PAGE = 100;
const SPARE = 8;

const grid = $("grid");
const header = $("header");
const body = $("body");

export const selection = new Set();

let view = null;
let widths = new Map();
let pages = new Map();
/** Pages from before the last change, drawn until the new ones arrive. Never edited. */
let stale = new Map();
let drawn = new Map();
let anchor = null;
let lead = null;
let column = 0;
let editing = null;
let on = { change() {}, error() {}, sort() {}, select() {}, rowMenu() {}, columnMenu() {}, edited() {} };

export const handle = (handlers) => { on = { ...on, ...handlers }; };
export const leadRow = () => lead;
export const focusGrid = () => grid.focus({ preventScroll: true });

// Showing a log

/** Draws a changed log. `row` is the only row that changed, if it was only one. */
export async function show(next, { row = null, keepSelection = true } = {}) {
  const columnsChanged = !view || next.columns.join("\n") !== view.columns.join("\n");
  view = next;
  // Answers on their way are for the old view and will be dropped, so ask again.
  waiting = new Map();
  if (row === null) {
    if (pages.size) stale = pages;
    pages = new Map();
  } else {
    const page = Math.floor(row / PAGE);
    if (pages.has(page)) stale.set(page, pages.get(page));
    pages.delete(page);
  }
  if (columnsChanged) stale = new Map();
  if (!keepSelection) selection.clear();
  for (const selected of selection) if (selected >= view.rows) selection.delete(selected);
  if (lead !== null && lead >= view.rows) lead = view.rows ? view.rows - 1 : null;
  if (!keepSelection || lead === null) anchor = lead = selection.size ? lead : null;

  if (columnsChanged) await measure();
  layOut();
  on.select();
}

export function reset() {
  view = null;
  widths = new Map();
  pages = new Map();
  stale = new Map();
  selection.clear();
  anchor = lead = null;
  grid.scrollTop = grid.scrollLeft = 0;
}

/** Widths for columns that have none yet, from the longest values near the top. */
async function measure() {
  if (view.columns.every((name) => widths.has(name))) return;
  const longest = await invoke("widest");
  const pen = document.createElement("canvas").getContext("2d");
  const font = getComputedStyle(grid).fontFamily;
  view.columns.forEach((name, index) => {
    if (widths.has(name)) return;
    pen.font = `600 11px ${font}`;
    // Room for the arrow a sort puts there.
    const title = pen.measureText(name).width + 16;
    pen.font = `13px ${font}`;
    const value = pen.measureText(shown(longest[index] ?? "")).width;
    widths.set(name, Math.ceil(Math.min(Math.max(title, value, 32) + 20, 320)));
  });
}

/** Where each column starts, the row numbers first. */
function edges() {
  const number = 18 + 8 * String(Math.max(view.rows, 1)).length;
  const columns = [];
  let left = number;
  for (const name of view.columns) {
    columns.push({ name, left, width: widths.get(name) });
    left += widths.get(name);
  }
  return { number, columns, total: left };
}

function place(cell, left, width) {
  cell.style.left = `${left}px`;
  cell.style.width = `${width}px`;
  return cell;
}

function layOut() {
  const layout = edges();
  const { number, columns, total } = layout;
  header.style.width = body.style.width = `${total}px`;
  body.style.height = `${view.rows * ROW}px`;
  grid.setAttribute("aria-rowcount", view.rows + 1);
  grid.setAttribute("aria-colcount", view.columns.length + 1);

  header.replaceChildren(place(make("div", { className: "cell number", textContent: "#" }), 0, number));
  columns.forEach(({ name, left, width }) => {
    const cell = make("div", { className: "cell", textContent: name, title: name });
    cell.dataset.column = name;
    cell.setAttribute("role", "columnheader");
    if (view.sorted_by === name) {
      cell.setAttribute("aria-sort", view.ascending ? "ascending" : "descending");
    }
    cell.append(make("div", { className: "grip" }));
    header.append(place(cell, left, width));
  });
  for (const [row, element] of drawn) {
    if (editing?.row === row) continue;
    element.remove();
    drawn.delete(row);
  }
  // A column can be dragged while a cell is being typed in. Its row stays, or the text
  // would go with it.
  const at = editing && columns.find(({ name }) => name === editing.name);
  if (at && drawn.has(editing.row)) {
    drawn.get(editing.row).style.width = `${total}px`;
    place(editing.field, at.left, at.width);
    fill(editing.row, layout);
  }
  draw();
}

/** Newlines would hide everything after the first line, so they are drawn as a mark. */
const shown = (value) => value.replace(/\r\n|\r|\n/g, "↵");

const onScreen = () => {
  const first = Math.max(0, Math.floor(grid.scrollTop / ROW) - SPARE);
  const last = Math.ceil((grid.scrollTop + grid.clientHeight) / ROW) + SPARE;
  return [first, Math.min(view.rows, last)];
};

function draw() {
  if (!view) return;
  const [first, last] = onScreen();
  for (const [row, element] of drawn) {
    if ((row < first || row >= last) && editing?.row !== row) {
      element.remove();
      drawn.delete(row);
    }
  }
  const layout = edges();
  for (let row = first; row < last; row++) {
    if (!drawn.has(row)) {
      const element = make("div", { className: row % 2 ? "row odd" : "row" });
      element.setAttribute("role", "row");
      element.setAttribute("aria-rowindex", row + 2);
      element.dataset.row = row;
      element.style.top = `${row * ROW}px`;
      element.style.width = `${layout.total}px`;
      drawn.set(row, element);
      body.append(element);
      fill(row, layout);
    }
    drawn.get(row).setAttribute("aria-selected", selection.has(row));
  }
  for (let page = Math.floor(first / PAGE); page * PAGE < last; page++) fetchPage(page);
}

function fill(row, layout) {
  const element = drawn.get(row);
  if (!element) return;
  const page = Math.floor(row / PAGE);
  const cells = (pages.get(page) ?? stale.get(page))?.[row % PAGE];
  const editor = editing?.row === row ? editing.field : null;
  const number = make("div", { className: "cell number", textContent: row + 1 });
  number.setAttribute("role", "rowheader");
  const parts = [place(number, 0, layout.number)];
  layout.columns.forEach(({ name, left, width }, index) => {
    const value = cells?.[index] ?? "";
    const cell = make("div", { className: "cell", textContent: shown(value) });
    cell.setAttribute("role", "gridcell");
    cell.dataset.column = name;
    if (value.length > 12) cell.title = value;
    parts.push(place(cell, left, width));
  });
  // Moving the editor would take the keyboard from it.
  for (const old of [...element.children]) if (old !== editor) old.remove();
  element.prepend(...parts);
}

let waiting = new Map();

function fetchPage(page) {
  if (pages.has(page)) return Promise.resolve();
  const key = `${view.revision}/${page}`;
  if (!waiting.has(key)) {
    const asked = view;
    const mine = waiting;
    const start = page * PAGE;
    waiting.set(key, invoke("rows", { start, end: start + PAGE })
      .then((answer) => {
        // The log moved on while this was coming. The new view asks for itself.
        if (view !== asked || answer.revision !== asked.revision) return;
        pages.set(page, answer.cells);
        stale.delete(page);
        const layout = edges();
        for (let row = start; row < start + PAGE; row++) fill(row, layout);
      })
      .catch(on.error)
      .finally(() => mine.delete(key)));
  }
  return waiting.get(key);
}

let frame = 0;
const drawSoon = () => {
  frame ||= requestAnimationFrame(() => { frame = 0; draw(); });
};
grid.addEventListener("scroll", drawSoon);
new ResizeObserver(drawSoon).observe(grid);

// Selecting

export function select(rows, { scroll = true } = {}) {
  selection.clear();
  for (const row of rows) selection.add(row);
  anchor = rows[0] ?? null;
  lead = rows.at(-1) ?? null;
  if (scroll && anchor !== null) reveal(anchor);
  draw();
  on.select();
}

export const selectAll = () => {
  if (view.rows) select(Array.from({ length: view.rows }, (_, row) => row), { scroll: false });
};

function selectTo(row) {
  const from = anchor ?? row;
  selection.clear();
  for (let at = Math.min(from, row); at <= Math.max(from, row); at++) selection.add(at);
  anchor = from;
  lead = row;
  draw();
  on.select();
}

function toggle(row) {
  if (!selection.delete(row)) selection.add(row);
  anchor = lead = row;
  draw();
  on.select();
}

export function reveal(row) {
  const room = grid.clientHeight - header.offsetHeight;
  if (row * ROW < grid.scrollTop) grid.scrollTop = row * ROW;
  else if ((row + 1) * ROW > grid.scrollTop + room) grid.scrollTop = (row + 1) * ROW - room;
}

function rowAt(y) {
  const within = y - body.getBoundingClientRect().top;
  return Math.floor(within / ROW);
}

const cellOf = (event) => event.target.closest?.("#body .cell[data-column]");

let dragging = null;

body.addEventListener("mousedown", (event) => {
  if (event.target.closest(".editor")) return;
  const row = rowAt(event.clientY);
  if (!view || row >= view.rows) return;
  const cell = cellOf(event);
  if (cell) column = view.columns.indexOf(cell.dataset.column);
  focusGrid();
  event.preventDefault();
  if (event.button === 2 || (event.button === 0 && event.ctrlKey && navigator.platform.startsWith("Mac"))) {
    // A right-click outside the selection takes the selection with it, so that the
    // highlight is what Delete is about to remove.
    if (!selection.has(row)) select([row], { scroll: false });
    return;
  }
  if (event.button !== 0) return;
  if (event.shiftKey) selectTo(row);
  else if (event.metaKey || event.ctrlKey) toggle(row);
  else select([row], { scroll: false });
  if (!event.metaKey && !event.ctrlKey) dragging = { y: event.clientY, timer: setInterval(dragOn, 40) };
});

/** Dragging selects a run of rows, and scrolls when it goes past an edge. */
function dragOn() {
  if (!dragging) return;
  const box = grid.getBoundingClientRect();
  const top = box.top + header.offsetHeight;
  if (dragging.y < top) grid.scrollTop -= Math.min(60, top - dragging.y);
  if (dragging.y > box.bottom) grid.scrollTop += Math.min(60, dragging.y - box.bottom);
  const y = Math.min(Math.max(dragging.y, top), box.bottom - 1);
  const row = Math.min(Math.max(rowAt(y), 0), view.rows - 1);
  if (row !== lead && row >= 0) selectTo(row);
}

const endDrag = () => {
  clearInterval(dragging?.timer);
  dragging = null;
};
window.addEventListener("mousemove", (event) => {
  if (!dragging) return;
  if (event.buttons === 0) return endDrag();
  dragging.y = event.clientY;
  dragOn();
});
window.addEventListener("mouseup", endDrag);
window.addEventListener("blur", endDrag);

grid.addEventListener("mousedown", (event) => {
  // The empty space below the last row.
  if (event.target === grid && event.button === 0 && event.offsetY < grid.clientHeight
      && event.offsetX < grid.clientWidth) select([]);
});

grid.addEventListener("contextmenu", (event) => {
  if (event.target.closest(".editor")) return;
  const title = event.target.closest("#header .cell[data-column]");
  if (title) on.columnMenu(title.dataset.column);
  else if (!event.target.closest("#header")) on.rowMenu();
});

// Keys. Those with Ctrl or Cmd are the menu's.

grid.addEventListener("keydown", (event) => {
  if (event.target !== grid || !view || event.metaKey || event.ctrlKey || event.altKey) return;
  const page = Math.max(1, Math.floor((grid.clientHeight - header.offsetHeight) / ROW) - 1);
  const last = view.rows - 1;
  const at = lead ?? -1;
  const moves = {
    ArrowDown: Math.min(at + 1, last), ArrowUp: lead === null ? last : Math.max(at - 1, 0),
    PageDown: Math.min(at + page, last), PageUp: Math.max(at - page, 0), Home: 0, End: last,
  };
  if (event.key in moves && view.rows) {
    const row = moves[event.key];
    if (event.shiftKey) selectTo(row);
    else select([row]);
    reveal(row);
  } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
    grid.scrollLeft += event.key === "ArrowLeft" ? -60 : 60;
  } else if ((event.key === "Delete" || event.key === "Backspace") && selection.size) {
    on.remove();
  } else if ((event.key === "Enter" || event.key === "F2") && lead !== null) {
    edit(lead, column);
  } else return;
  event.preventDefault();
});

// The header

let resizing = null;
header.addEventListener("pointerdown", (event) => {
  if (!event.target.matches(".grip") || event.button !== 0) return;
  const name = event.target.parentElement.dataset.column;
  resizing = { name, from: event.clientX, width: widths.get(name) };
  header.setPointerCapture(event.pointerId);
  event.preventDefault();
});
header.addEventListener("pointermove", (event) => {
  if (!resizing) return;
  widths.set(resizing.name, Math.max(40, resizing.width + event.clientX - resizing.from));
  layOut();
});
header.addEventListener("pointerup", () => { setTimeout(() => { resizing = null; }); });
header.addEventListener("pointercancel", () => { resizing = null; });
header.addEventListener("click", (event) => {
  const name = event.target.closest(".cell")?.dataset.column;
  if (name && !resizing && !event.target.matches(".grip")) on.sort(name);
});

// Editing a cell

body.addEventListener("dblclick", (event) => {
  const cell = cellOf(event);
  if (cell) edit(rowAt(event.clientY), view.columns.indexOf(cell.dataset.column));
});

/** Opens a cell. Waits for the current value first: an edit starts from what is there. */
export async function edit(row, index) {
  if (!view || row < 0 || row >= view.rows || !view.columns[index]) return;
  const asked = view;
  await fetchPage(Math.floor(row / PAGE));
  const value = pages.get(Math.floor(row / PAGE))?.[row % PAGE]?.[index];
  if (view !== asked || editing || value === undefined) return;
  column = index;
  if (selection.size !== 1 || !selection.has(row)) select([row]);
  reveal(row);
  draw();

  const { left, width } = edges().columns[index];
  if (left < grid.scrollLeft) grid.scrollLeft = left;
  else if (left + width > grid.scrollLeft + grid.clientWidth) grid.scrollLeft = left + width - grid.clientWidth;

  // A textarea, not an input: an input drops line breaks from a value without a word.
  const field = place(make("textarea", { className: "editor", value, rows: 1, spellcheck: false }), left, width);
  field.setAttribute("aria-label", `${view.columns[index]}, row ${row + 1}`);
  field.setAttribute("autocorrect", "off");
  field.setAttribute("autocapitalize", "off");
  editing = { row, index, name: view.columns[index], field, value, start: field.value, revision: view.revision };
  field.addEventListener("keydown", editorKey);
  field.addEventListener("input", () => {
    if (!editing?.told) invoke("typing", { on: true });
    if (editing) editing.told = true;
  });
  // Clicking away finishes the edit, as Return does. Losing the whole window does not.
  field.addEventListener("blur", () => { if (document.hasFocus() && editing?.field === field) on.edited(); });
  drawn.get(row).append(field);
  field.focus({ preventScroll: true });
  field.select();
}

function editorKey(event) {
  if (event.isComposing || event.metaKey || event.ctrlKey) return;
  if (event.key === "Enter" && event.altKey) document.execCommand("insertText", false, "\n");
  else if (event.key === "Enter") on.edited();
  else if (event.key === "Escape") {
    if (closeEditor()?.told) invoke("typing", { on: false });
  }
  else if (event.key === "Tab") {
    const step = event.shiftKey ? -1 : 1;
    const flat = editing.row * view.columns.length + editing.index + step;
    on.edited([Math.floor(flat / view.columns.length), flat % view.columns.length]);
  } else return;
  event.preventDefault();
  event.stopPropagation();
}

function closeEditor() {
  const was = editing;
  editing = null;
  if (!was) return null;
  const hadFocus = document.activeElement === was.field;
  was.field.remove();
  if (hadFocus) focusGrid();
  return was;
}

export const isEditing = () => editing !== null;

/** Puts back the kind of line break the value had; a textarea makes them all "\n". */
function withBreaks(text, original) {
  if (original.includes("\r\n")) return text.replace(/\n/g, "\r\n");
  return original.includes("\r") && !original.includes("\n") ? text.replace(/\n/g, "\r") : text;
}

/**
 * Finishes any edit in progress, so that the log is what the screen shows. Everything
 * that reads or changes the log waits for this first.
 */
export async function commitEdit() {
  const was = closeEditor();
  if (!was) return;
  try {
    // Untouched is not an edit, even where the field could not hold the value exactly.
    if (was.field.value !== was.start) {
      const { name, row, value, revision } = was;
      const typed = withBreaks(was.field.value, value);
      const changed = await invoke("set_value", { row, column: name, value: typed, revision });
      await show(changed.view, { row: changed.row });
      on.change(changed.view);
    }
  } finally {
    if (was.told) await invoke("typing", { on: false });
  }
}
