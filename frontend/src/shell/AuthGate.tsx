import { useEffect, useRef, useState, type FormEvent } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ErgonLogo } from "@/shell/ErgonLogo";
import { call, loginLocal,setupInitialAdmin, type AuthMePayload } from "@/lib/api";
import { attachUserInvalidAriaSync } from "@/lib/formValidation";

export function AuthGate({
  auth,
  onAuthenticated,
}: {
  auth: AuthMePayload;
  onAuthenticated: () => Promise<void>;
}) {
  const formRef = useRef<HTMLFormElement>(null);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [setupCode, setSetupCode] = useState("");
  const [code, setCode] = useState("");
  const [needCode, setNeedCode] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");

  const isSetup = Boolean(auth.needs_setup);
  // With company sign-in on, that button is the way in; a password form stays one click behind it.
  const company = Boolean(auth.oidc_enabled) && !isSetup;
  const [showForm, setShowForm] = useState(!company);
  // A one-tap sign-in link carries its code after "#", which browsers never send to a server on their own.
  const [invite] = useState(() => new URLSearchParams(window.location.hash.slice(1)).get("invite") ?? "");
  const [invited, setInvited] = useState("");

  useEffect(() => attachUserInvalidAriaSync(formRef.current), [showForm]);

  // A company sign-in that was refused comes back here with one plain sentence after "#".
  useEffect(() => {
    const why = new URLSearchParams(window.location.hash.slice(1)).get("sso_error");
    if (!why) return;
    setError(why);
    window.history.replaceState(null, "", window.location.pathname + window.location.search);
  }, []);

  useEffect(() => {
    if (!invite) return;
    void call<{ name: string }>("/api/auth/invite", { method: "POST", body: { token: invite, peek: true } }).then((r) =>
      r.ok ? setInvited(r.data.name) : setError(r.error || "This link did not work."),
    );
  }, [invite]);

  const openInvite = async () => {
    setSubmitting(true);
    const r = await call("/api/auth/invite", { method: "POST", body: { token: invite } });
    setSubmitting(false);
    if (!r.ok) return setError(r.error || "This link did not work.");
    window.history.replaceState(null, "", window.location.pathname);
    await onAuthenticated();
  };

  if (invited) {
    return (
      <main className="grid min-h-dvh place-items-center bg-canvas px-4 py-10">
        <div className="w-full max-w-sm rounded-panel border border-hairline bg-surface p-6 shadow-shell">
          <ErgonLogo size="md" />
          <h1 className="mt-4 text-title font-medium text-ink">Welcome, {invited.split(" ")[0]}</h1>
          <p className="mt-1 text-sm text-ink-2">Your own assistant is ready.</p>
          {error && (
            <p role="alert" className="mt-3 text-sm text-destructive-foreground">
              {error}
            </p>
          )}
          <Button className="mt-5 w-full" loading={submitting} onClick={() => void openInvite()}>
            Open Ergon
          </Button>
        </div>
      </main>
    );
  }

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (formRef.current && !formRef.current.checkValidity()) {
      formRef.current.reportValidity();
      return;
    }
    setError("");
    setSubmitting(true);
    const res = isSetup
      ? await setupInitialAdmin({
          username: username.trim(),
          password,
          display_name: displayName.trim() || undefined,
          setup_code: auth.setup_code_required ? setupCode.trim() : undefined,
        })
      : await loginLocal({ username: username.trim(), password, code: needCode ? code.trim() : undefined });
    setSubmitting(false);

    if (!res.ok) {
      if (/two-step/i.test(res.error ?? "")) setNeedCode(true);
      setError(res.error || "Check your username and password and try again.");
      return;
    }
    await onAuthenticated();
  };

  return (
    <main className="grid min-h-dvh place-items-center bg-canvas px-4 py-10">
      <div className="w-full max-w-sm rounded-panel border border-hairline bg-surface p-6 shadow-shell">
        <ErgonLogo size="md" />
        <h1 className="mt-4 text-title font-medium text-ink">
          {isSetup ? "Set up your Ergon workspace" : "Sign in to Ergon"}
        </h1>
        <p className="mt-1 text-sm text-ink-2">
          {isSetup
            ? "Create your sign-in. This first account is the administrator: it adds everyone else."
            : company
            ? "Use your company account. No new password to remember."
            : "Use the username and password you were given, or ask your administrator for a new sign-in link."}
        </p>

        {company && (
          <div className="mt-5 flex flex-col gap-3">
            {error && !showForm && (
              <p role="alert" className="rounded-md bg-tag-dev-bg px-3 py-2 text-xs font-medium text-destructive-foreground">
                {error}
              </p>
            )}
            <Button
              className="w-full"
              onClick={() =>
                window.location.assign(`/api/auth/oidc/login?next=${encodeURIComponent(window.location.pathname + window.location.search)}`)
              }
            >
              Sign in with your company account
            </Button>
            {!showForm && (
              <button type="button" className="text-xs text-ink-3 underline" onClick={() => setShowForm(true)}>
                Use a username and password instead
              </button>
            )}
          </div>
        )}

        <form ref={formRef} onSubmit={(e) => void handleSubmit(e)} noValidate hidden={!showForm} className="mt-5 flex flex-col gap-3.5">
          {isSetup && auth.setup_code_required && (
            <div className="field-group flex flex-col gap-1">
              <label htmlFor="auth-setup-code" className="text-xs font-medium text-ink">
                Setup code
              </label>
              <Input
                id="auth-setup-code"
                required
                autoComplete="off"
                spellCheck={false}
                value={setupCode}
                onChange={(e) => setSetupCode(e.target.value)}
                placeholder="xxxx-xxxx-xxxx-xxxx-xxxx"
                className="font-mono"
              />
              <p className="text-xs text-ink-3">
                Printed in the server log when this workspace first started (in Coolify: open the
                Ergon resource, then Logs). It stops working once the administrator exists.
              </p>
            </div>
          )}

          {isSetup && (
            <div className="field-group flex flex-col gap-1">
              <label htmlFor="auth-display" className="text-xs font-medium text-ink">
                Display name
              </label>
              <Input
                id="auth-display"
                value={displayName}
                onChange={(e) => setDisplayName(e.target.value)}
                placeholder="Alex Rivera"
                autoComplete="name"
              />
            </div>
          )}

          <div className="field-group flex flex-col gap-1">
            <label htmlFor="auth-user" className="text-xs font-medium text-ink">
              Username
            </label>
            <Input
              id="auth-user"
              required
              minLength={2}
              autoComplete="username"
              data-error="auth-user-error"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              placeholder="alex"
            />
            <span id="auth-user-error" className="field-error">
              Enter your username.
            </span>
          </div>

          <div className="field-group flex flex-col gap-1">
            <label htmlFor="auth-pass" className="text-xs font-medium text-ink">
              Password
            </label>
            <Input
              id="auth-pass"
              type="password"
              required
              minLength={isSetup ? 8 : 1}
              autoComplete={isSetup ? "new-password" : "current-password"}
              data-error="auth-pass-error"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder="••••••••"
            />
            <span id="auth-pass-error" className="field-error">
              {isSetup ? "Use at least 8 characters." : "Enter your password."}
            </span>
          </div>

          {needCode && (
            <div className="field-group flex flex-col gap-1">
              <label htmlFor="auth-code" className="text-xs font-medium text-ink">
                Code from your authenticator app
              </label>
              <Input
                id="auth-code"
                inputMode="numeric"
                autoComplete="one-time-code"
                autoFocus
                value={code}
                onChange={(e) => setCode(e.target.value)}
                placeholder="123456"
                className="font-mono"
              />
            </div>
          )}

          {error && showForm && (
            <p role="alert" className="rounded-md bg-tag-dev-bg px-3 py-2 text-xs font-medium text-destructive-foreground">
              {error}
            </p>
          )}

          <Button type="submit" className="mt-1 w-full" loading={submitting}>
            {isSetup ? "Create workspace" : "Sign in"}
          </Button>
        </form>
      </div>
    </main>
  );
}
