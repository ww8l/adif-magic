// The three commands with a conversation in them. In each the app proposes and the
// operator decides, and nothing is written until the last question is answered.

import { ask, invoke, listen, make, showProblem, ticks } from "./common.js";

const plural = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

// Duplicates

const USUAL = ["QSO_DATE", "CALL", "BAND", "MODE"];

export async function duplicates({ view, show, toast }) {
  const { columns, revision } = view();
  if (!columns.length) return toast("There is nothing to compare.");
  const choice = ticks(columns, (index) => USUAL.includes(columns[index]));
  const go = await ask({
    title: "Which fields make two QSOs the same?",
    text: "QSOs that match on every ticked field are duplicates. The first of each set is "
      + "kept, and you see the rest before anything is deleted.",
    body: choice.list,
    buttons: [[null, "Cancel"], [true, "Find Duplicates"]],
  });
  if (!go) return;
  const fields = choice.ticked().map((index) => columns[index]);
  if (!fields.length) {
    return void await ask({
      title: "Tick at least one field.",
      text: "With nothing to compare, every QSO would be a duplicate of the first.",
    });
  }

  const found = await invoke("duplicates", { fields });
  if (!found.length) {
    return void await ask({
      title: "No duplicates found.", text: `No two QSOs match on ${fields.join(", ")}.`,
    });
  }
  const doomed = ticks(found.map((line) => line.text));
  const sure = await ask({
    title: `${plural(found.length, "duplicate QSO")} found.`,
    text: "Untick any you want to keep. The file on disk does not change until you save.",
    body: doomed.list,
    buttons: [[null, "Cancel"], [true, "Delete"]],
  });
  const rows = doomed.ticked().map((index) => found[index].row);
  if (sure && rows.length) {
    await show(await invoke("delete_rows", { rows, revision }), { keepSelection: false });
  }
}

// POTA (§10.2)

export async function pota({ toast }) {
  const field = make("input", { type: "text", placeholder: "US-1234", spellcheck: false });
  field.setAttribute("aria-label", "Park reference");
  const go = await ask({
    title: "Stamp a park reference",
    text: "Writes a new file with this reference on every QSO that does not have one. "
      + "Enter several, separated by commas, and you get a file for each park with every "
      + "QSO in it. The log you have open does not change.",
    body: field,
    buttons: [[null, "Cancel"], [true, "Continue"]],
  });
  if (!go) return;
  const { parks, odd, existing } = await invoke("pota_parks", { text: field.value });
  if (!parks.length) return toast("No park reference was entered.");

  if (odd.length) {
    const useIt = await ask({
      title: odd.length === 1
        ? `${odd[0]} does not look like a park reference.`
        : `These do not look like park references: ${odd.join(", ")}`,
      text: "They are usually like US-1234. Use it anyway?",
      buttons: [[null, "Cancel"], [true, "Use It"]],
    });
    if (!useIt) return;
  }

  let replaceExisting = false;
  if (existing) {
    const answer = await ask({
      title: `${plural(existing, "row already has a park reference", "rows already have park references")}. Replace them in the output?`,
      text: "The log you have open does not change either way.",
      buttons: [[null, "Cancel"], ["keep", "Keep Existing"], ["replace", "Replace"]],
    });
    if (!answer) return;
    replaceExisting = answer === "replace";
  }

  const place = await invoke("pota_destination", { parks });
  if (!place) return;

  let names = place.names;
  for (;;) {
    const fields = names.map((value, index) => {
      const input = make("input", { type: "text", value, spellcheck: false });
      input.setAttribute("aria-label", `Filename for ${parks[index]}`);
      return input;
    });
    const write = await ask({
      title: `Write ${parks.length === 1 ? "this file" : `${parks.length} files`} to ${place.folder_name}?`,
      text: !place.has_callsign
        ? "This log has no STATION_CALLSIGN or OPERATOR, so the callsign is missing from the name. Add it here."
        : parks.length === 1
          ? `Every QSO without a park reference gets ${parks[0]}.`
          : "Each file holds every QSO, and differs only in the park reference.",
      body: make("div", { className: "names" }, ...fields),
      buttons: [[null, "Cancel"], [true, "Write"]],
    });
    if (!write) return;
    names = fields.map((input) => input.value);

    const request = {
      parks, names, folder: place.folder, replace_existing: replaceExisting, overwrite: false,
    };
    let result = await invoke("pota_write", { request });
    if (result.kind === "exists") {
      const over = await ask({
        title: result.names.length === 1
          ? `${result.names[0]} already exists.`
          : `${result.names.length} of these files already exist.`,
        text: `Replace ${result.names.length === 1 ? "it" : "them"}?`,
        buttons: [[null, "Cancel"], [true, "Replace"]],
      });
      if (!over) return;
      result = await invoke("pota_write", { request: { ...request, overwrite: true } });
    }
    if (result.kind === "written") {
      return toast(parks.length === 1 ? "The file has been written." : `${parks.length} files have been written.`);
    }
    // Back to the names as they were typed, not to the start.
    await showProblem(result.problem);
  }
}

// QRZ (§10.4). The only command that uses the network, and only when it is chosen.

export async function qrz({ rows, show }) {
  const chosenRows = rows();
  const ready = await invoke("qrz_prepare", { rows: chosenRows });
  if (!ready.configured) {
    const open = await ask({
      title: "No QRZ account has been entered.",
      text: "The lookup needs a QRZ XML subscription. Enter the username and password in "
        + `Settings and they are kept in ${ready.store}.`,
      buttons: [[null, "Cancel"], [true, "Open Settings…"]],
    });
    if (open) await invoke("menu_action", { id: "settings" });
    return;
  }
  if (!ready.callsigns) {
    return void await ask({
      title: "Nothing to look up.",
      text: chosenRows.length
        ? "None of the selected rows has a callsign."
        : "This log has no callsigns in its CALL column.",
    });
  }

  const choice = ticks(ready.fields, (index) => ready.chosen.includes(ready.fields[index]));
  const go = await ask({
    title: `Look up ${plural(ready.callsigns, "callsign")} at QRZ?`,
    text: (chosenRows.length ? "" : "Nothing is selected, so this covers the whole log. ")
      + "Only empty cells are filled. You see every value before it is written.",
    body: choice.list,
    buttons: [[null, "Cancel"], [true, "Look Up"]],
  });
  const fields = choice.ticked().map((index) => ready.fields[index]);
  if (!go || !fields.length) return;

  const found = await lookUp(chosenRows, fields, ready.callsigns);
  if (!found.fills.length) {
    const full = found.found_any ? "Everything QRZ returned is already filled in." : "";
    return void await ask({
      title: "Nothing to fill.", text: [found.outcome, full].filter(Boolean).join(" "),
    });
  }
  const cells = ticks(found.fills);
  const fill = await ask({
    title: `Fill ${plural(found.fills.length, "cell")} from QRZ?`,
    text: `${found.outcome} Untick anything you would rather leave empty. The file on disk `
      .trimStart() + "does not change until you save.",
    body: cells.list,
    buttons: [[null, "Cancel"], [true, "Fill"]],
  });
  const chosen = cells.ticked();
  if (fill && chosen.length) await show(await invoke("qrz_fill", { chosen }));
}

/** Runs the lookup behind a progress bar. Stopping keeps what has already come back. */
async function lookUp(rows, fields, total) {
  const bar = make("progress", { max: total, value: 0 });
  const label = make("p", { textContent: `Looking up 1 of ${total}…` });
  const stop = make("button", { type: "button", textContent: "Stop" });
  stop.addEventListener("click", () => {
    stop.disabled = true;
    label.textContent = "Stopping…";
    invoke("qrz_cancel");
  });
  const forget = await listen("lookup", ([done]) => {
    bar.value = done;
    if (!stop.disabled) label.textContent = done < total ? `Looking up ${done + 1} of ${total}…` : "Finishing…";
  });
  let finish;
  ask({
    title: "Asking QRZ",
    body: make("div", {}, bar, label, make("div", { className: "buttons" }, stop)),
    buttons: [],
    onShow: (close) => { finish = close; },
  });
  try {
    return await invoke("qrz_lookup", { rows, fields });
  } finally {
    finish(null);
    forget();
  }
}
