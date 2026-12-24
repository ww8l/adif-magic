import { $, editText, invoke, listen, modalOpen, showProblem, textField, useShortcuts } from "./common.js";

function show(preferences) {
  $("username").value = preferences.username;
  $("password").value = "";
  $("status").textContent = preferences.status;
  $("remove").disabled = !preferences.stored;
  $("my-sig").checked = preferences.write_my_sig;
}

const tryTo = (act) => act().catch(showProblem);
const tellMenu = () =>
  invoke("context", { context: { text: textField() !== null, selection: false, modal: modalOpen() } });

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
window.addEventListener("focus", tellMenu);

const { mac } = await invoke("screen");
if (!mac) useShortcuts();
await listen("action", (id) => tryTo(() => editText(id)));
show(await invoke("preferences"));
tellMenu();
