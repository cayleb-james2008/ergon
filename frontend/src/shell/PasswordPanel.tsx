import { useState, type FormEvent } from "react";
import { Lock } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { changeOwnPassword } from "@/lib/api";

/** Everyone can replace the password they were handed. */
export function PasswordPanel() {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    if (next.length < 8) {
      setError("Use at least 8 characters.");
      return;
    }
    if (next !== again) {
      setError("The two new passwords are not the same.");
      return;
    }
    setBusy(true);
    const res = await changeOwnPassword({ current_password: current, new_password: next });
    setBusy(false);
    if (res.ok) {
      setCurrent("");
      setNext("");
      setAgain("");
      toast.success("Your password is changed.");
    } else {
      setError(res.error || "The password was not changed. Check the current one.");
    }
  };

  return (
    <section
      aria-labelledby="password-heading"
      className="flex flex-col gap-2.5 border-t border-hairline pt-4"
      data-testid="password-panel"
    >
      <span
        id="password-heading"
        className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-3"
      >
        <Lock className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
        Change my password
      </span>
      <form onSubmit={(e) => void submit(e)} className="flex flex-col gap-2 rounded-lg bg-board p-3 text-sm">
        <label htmlFor="pw-current" className="text-xs font-medium text-ink">
          Current password
        </label>
        <Input
          id="pw-current"
          type="password"
          autoComplete="current-password"
          value={current}
          onChange={(e) => setCurrent(e.target.value)}
        />
        <label htmlFor="pw-new" className="text-xs font-medium text-ink">
          New password
        </label>
        <Input
          id="pw-new"
          type="password"
          autoComplete="new-password"
          value={next}
          onChange={(e) => setNext(e.target.value)}
        />
        <label htmlFor="pw-again" className="text-xs font-medium text-ink">
          New password again
        </label>
        <Input
          id="pw-again"
          type="password"
          autoComplete="new-password"
          value={again}
          onChange={(e) => setAgain(e.target.value)}
        />
        {error && (
          <p role="alert" className="rounded-md bg-tag-dev-bg px-3 py-2 text-xs font-medium text-destructive-foreground">
            {error}
          </p>
        )}
        <div className="flex justify-end">
          <Button type="submit" size="sm" loading={busy} disabled={!current || !next || !again}>
            Change password
          </Button>
        </div>
      </form>
    </section>
  );
}
