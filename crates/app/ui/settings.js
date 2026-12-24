import { $, editText, invoke, listen, showProblem, tellMenu, useShortcuts } from "./common.js";

function show(preferences) {
  $("username").value = preferences.username;
  $("password").value = "";
  $("status").textContent = preferences.status;
  $("remove").disabled = !preferences.stored;
  $("my-sig").checked = preferences.write_my_sig;
}

const tryTo = (act) => act().catch(showProblem);

$("qrz").addEventListener("submit", (event) => {
  event.preventDefault();
  tryTo(async () => show(await invoke("store_qrz", {
    username: $("username").value, secret: $("password").value,
  })));
});
$("remove").addEventListener("click", () => tryTo(async () => show(await invoke("remove_qrz"))));
$("my-sig").addEventListener("change", () =>
  tryTo(() => invoke("set_write_my_sig", { on: $("my-sig").checked })));

for (const event of ["focusin", "focusout"]) document.addEventListener(event, () => setTimeout(tellMenu));
window.addEventListener("focus", () => tellMenu());

const { mac } = await invoke("screen");
const act = (id) => tryTo(() => editText(id));
if (!mac) useShortcuts(act);
await listen("action", act);
show(await invoke("preferences"));
tellMenu();
