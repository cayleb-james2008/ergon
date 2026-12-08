// The office desk is a company app a preset ships, not part of every Ergon. Journeys register it the way a preset does, then open it from the Library.
export const registerDesk = (octx, BASE) =>
  octx.request.post(BASE + "api/library/apps", { data: { id: "office-desk", name: "Office desk", description: "Company mail and customer estimates.", url: "/ergon/office-desk", auto_install: true } });

/** `toLibrary` opens the Library page for whoever this is (manager menu, phone menu or employee sidebar). */
export async function openDesk(p, toLibrary) {
  await toLibrary();
  await p.getByRole("listitem").filter({ hasText: "Office desk" }).getByRole("button", { name: "Open", exact: true }).click();
  await p.getByTestId("desk-view").or(p.getByTestId("desk-setup")).first().waitFor({ timeout: 10000 });
}
