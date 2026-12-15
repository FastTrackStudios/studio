const menu = document.querySelector<HTMLButtonElement>(".menu")!;
function toggle(open: boolean) {
  menu.setAttribute("aria-expanded", String(open));
  menu.textContent = open ? "Close" : "Menu";
}
menu.addEventListener("click", () =>
  toggle(menu.getAttribute("aria-expanded") !== "true"),
);
document.addEventListener("click", (event) => {
  if (event.target !== menu) toggle(false);
});
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && menu.getAttribute("aria-expanded") === "true") {
    toggle(false);
    menu.focus();
  }
});
const cues = document.querySelectorAll<HTMLButtonElement>(".cues button");
const values = document.querySelectorAll("[data-value]");
for (const cue of cues)
  cue.addEventListener("click", () => {
    for (const other of cues)
      other.setAttribute("aria-pressed", String(cue === other));
    const parts = [cue.textContent, cue.dataset.patch!, cue.dataset.light!];
    values.forEach((element, index) => {
      element.textContent = parts[index];
    });
  });

const previews = document.querySelectorAll<HTMLButtonElement>(".picker button");
for (const button of previews)
  button.addEventListener("click", () => {
    const desktop =
      document.querySelector<HTMLImageElement>("#preview .desktop")!;
    const phone = document.querySelector<HTMLImageElement>("#preview .phone")!;
    desktop.src = "/_site/" + button.dataset.desktop + ".webp";
    desktop.alt = button.dataset.alt!;
    phone.src = "/_site/" + button.dataset.phone + ".webp";
    phone.alt = button.textContent + " on a phone";
    for (const other of previews)
      other.setAttribute("aria-pressed", String(other === button));
  });
// Keep the selected product view visible when its summary is pressed again.
for (const summary of document.querySelectorAll("summary"))
  summary.addEventListener("click", (event) => {
    if (summary.parentElement?.hasAttribute("open")) event.preventDefault();
  });
