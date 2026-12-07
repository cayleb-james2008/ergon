/** The sign-in sheet as [name, username, password] rows. New people get a link, not a password,
 *  so the administrator sets one here for the scripted sign-ins that follow. */
export async function signIns(p) {
  const rows = await p.getByTestId("people-created").locator("li > span").evaluateAll((els) => els.map((el) => [el.firstChild.textContent.trim(), el.querySelector("span").textContent.trim()]));
  return p.evaluate(async (rows) => {
    const { users } = await (await fetch("/api/auth/users")).json();
    return Promise.all(rows.map(async ([name, username]) => {
      const password = `Pw-${crypto.randomUUID()}`;
      const id = users.find((u) => u.username === username)?.id;
      await fetch(`/api/auth/users/${id}`, { method: "PATCH", headers: { "content-type": "application/json" }, body: JSON.stringify({ password }) });
      return [name, username, password];
    }));
  }, rows);
}
