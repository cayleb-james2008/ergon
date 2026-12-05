import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Copy, KeyRound, UserPlus, Users } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import {
  createAuthUser,
  listAuthUsers,
  updateAuthUser,
  type AuthRole,
  type AuthUserRecord,
} from "@/lib/api";

const ROLE_LABEL: Record<string, string> = {
  admin: "Administrator",
  member: "Employee",
  pm: "Project manager",
  ae: "Account executive",
  office: "Office",
  installer: "Installer",
};

const roleLabel = (r: string) => ROLE_LABEL[r] ?? r;

/** 14 characters, no look-alikes (0/O, 1/l/I), from the browser's secure random source. */
function generatePassword(): string {
  const alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
  const bytes = new Uint8Array(14);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => alphabet[b % alphabet.length]).join("");
}

function usernameFrom(name: string): string {
  const first = name.trim().split(/\s+/)[0] ?? "";
  return first.toLowerCase().replace(/[^a-z0-9._-]/g, "");
}

type Parsed = { display_name: string; username: string };

/** One person per line: "Full Name" or "Full Name, username". */
function parseLines(text: string): Parsed[] {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .map((line) => {
      const [name, user] = line.split(",").map((s) => s.trim());
      return { display_name: name, username: (user || usernameFrom(name)).toLowerCase() };
    });
}

type Created = { display_name: string; username: string; password: string };

export function PeoplePanel() {
  const [users, setUsers] = useState<AuthUserRecord[]>([]);
  const [roles, setRoles] = useState<AuthRole[]>(["member"]);
  const [loading, setLoading] = useState(true);
  const [lines, setLines] = useState("");
  const [role, setRole] = useState<AuthRole>("member");
  const [busy, setBusy] = useState(false);
  const [created, setCreated] = useState<Created[]>([]);
  const [problems, setProblems] = useState<string[]>([]);

  const reload = useCallback(async () => {
    const res = await listAuthUsers();
    if (res.ok) {
      setUsers(res.data.users);
      if (res.data.roles?.length) setRoles(res.data.roles);
    }
    setLoading(false);
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const addPeople = async (e: FormEvent) => {
    e.preventDefault();
    const people = parseLines(lines);
    if (!people.length) return;
    setBusy(true);
    setProblems([]);
    const made: Created[] = [];
    const failed: string[] = [];
    for (const p of people) {
      const password = generatePassword();
      const res = await createAuthUser({
        username: p.username,
        password,
        role,
        display_name: p.display_name,
      });
      if (res.ok) made.push({ ...p, password });
      else failed.push(`${p.display_name} (${p.username}): ${res.error || "could not be created"}`);
    }
    setBusy(false);
    setCreated(made);
    setProblems(failed);
    if (made.length) {
      toast.success(`Created ${made.length} ${made.length === 1 ? "account" : "accounts"}.`);
      setLines("");
    }
    if (failed.length) toast.error(`${failed.length} could not be created.`);
    await reload();
  };

  const copySheet = () => {
    const text = created
      .map((c) => `${c.display_name}\tusername: ${c.username}\tpassword: ${c.password}`)
      .join("\n");
    void navigator.clipboard?.writeText(text);
    toast.success("Sign-in sheet copied. Passwords are not shown again.");
  };

  const resetPassword = async (u: AuthUserRecord) => {
    const password = generatePassword();
    const res = await updateAuthUser(u.id, { password });
    if (res.ok) {
      setCreated([{ display_name: u.display_name, username: u.username, password }]);
      setProblems([]);
      toast.success(`New password set for ${u.display_name}.`);
    } else {
      toast.error(res.error || "Could not reset the password.");
    }
  };

  const toggleDisabled = async (u: AuthUserRecord) => {
    const res = await updateAuthUser(u.id, { disabled: !u.disabled });
    if (res.ok) await reload();
    else toast.error(res.error || "Could not change this account.");
  };

  const count = parseLines(lines).length;

  return (
    <section
      aria-labelledby="people-heading"
      className="flex flex-col gap-3 border-t border-hairline pt-4"
      data-testid="people-panel"
    >
      <span
        id="people-heading"
        className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3"
      >
        <Users className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        People &amp; sign-in accounts
      </span>

      <div className="rounded-lg bg-board p-3 text-sm">
        {loading ? (
          <p className="text-ink-2">Loading accounts…</p>
        ) : (
          <ul className="flex flex-col divide-y divide-hairline">
            {users.map((u) => (
              <li key={u.id} className="flex flex-wrap items-center justify-between gap-2 py-2">
                <div className="min-w-0">
                  <div className="truncate font-medium text-ink">
                    {u.display_name}
                    {u.disabled && <span className="ml-2 text-xs text-ink-3">(turned off)</span>}
                  </div>
                  <div className="truncate text-xs text-ink-2">
                    {u.username} · {roleLabel(u.role)}
                    {u.last_login_ms ? "" : " · has not signed in yet"}
                  </div>
                </div>
                <div className="flex items-center gap-1.5">
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={() => void resetPassword(u)}
                    aria-label={`Set a new password for ${u.display_name}`}
                  >
                    <KeyRound className="size-3" strokeWidth={1.5} aria-hidden="true" />
                    New password
                  </Button>
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={() => void toggleDisabled(u)}
                    aria-label={`${u.disabled ? "Turn on" : "Turn off"} the account for ${u.display_name}`}
                  >
                    {u.disabled ? "Turn on" : "Turn off"}
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </div>

      <form onSubmit={(e) => void addPeople(e)} className="flex flex-col gap-2 rounded-lg bg-board p-3">
        <label htmlFor="people-lines" className="text-xs font-medium text-ink">
          Add people (one per line: full name, or full name then a comma and a username)
        </label>
        <Textarea
          id="people-lines"
          value={lines}
          onChange={(e) => setLines(e.target.value)}
          rows={4}
          placeholder={"Janis Stewart\nSasha Petrova, sasha\nJoe Alvarez"}
          spellCheck={false}
        />
        <div className="flex flex-wrap items-center justify-between gap-2">
          <label className="flex items-center gap-2 text-xs text-ink-2">
            Role
            <select
              value={role}
              onChange={(e) => setRole(e.target.value as AuthRole)}
              className="h-8 rounded-md border border-hairline bg-surface px-2 text-xs text-ink"
            >
              {roles.map((r) => (
                <option key={r} value={r}>
                  {roleLabel(r)}
                </option>
              ))}
            </select>
          </label>
          <Button type="submit" size="sm" loading={busy} disabled={count === 0}>
            <UserPlus className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
            Create {count > 1 ? `${count} accounts` : "account"}
          </Button>
        </div>
        <p className="text-xs text-ink-3">
          Each person gets a generated password, shown once below. They can change it after signing in.
        </p>
      </form>

      <div aria-live="polite" className="flex flex-col gap-2">
        {problems.length > 0 && (
          <ul
            role="alert"
            className="rounded-md bg-tag-dev-bg px-3 py-2 text-xs font-medium text-destructive-foreground"
          >
            {problems.map((p) => (
              <li key={p}>{p}</li>
            ))}
          </ul>
        )}
        {created.length > 0 && (
          <div className="rounded-lg border border-hairline bg-surface p-3" data-testid="people-created">
            <div className="mb-2 flex items-center justify-between gap-2">
              <span className="text-xs font-medium text-ink">
                Sign-in sheet — shown once, copy it now
              </span>
              <Button variant="outline" size="xs" onClick={copySheet}>
                <Copy className="size-3" strokeWidth={1.5} aria-hidden="true" />
                Copy all
              </Button>
            </div>
            <table className="w-full text-left text-xs">
              <thead className="text-ink-3">
                <tr>
                  <th className="pb-1 font-medium">Name</th>
                  <th className="pb-1 font-medium">Username</th>
                  <th className="pb-1 font-medium">Password</th>
                </tr>
              </thead>
              <tbody>
                {created.map((c) => (
                  <tr key={c.username}>
                    <td className="py-0.5 text-ink">{c.display_name}</td>
                    <td className="py-0.5 font-mono text-ink">{c.username}</td>
                    <td className="py-0.5 font-mono text-ink">{c.password}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </section>
  );
}
