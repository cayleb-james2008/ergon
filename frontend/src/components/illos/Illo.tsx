// Illos "Interface" theme (https://illos.dev/license), the theme Illos names for empty states inside an app.
// Only pictures that show what the empty place is for are used; the licence comment stays in each SVG.
import teamInvite from "./team-invite.svg?raw";
import "./illos.css";

const art = { team: teamInvite };

/** An empty place whose next step is easier to show than to say: the picture, then one short line. */
export function Illo({ name, children }: { name: keyof typeof art; children?: string }) {
  return (
    <figure className="flex min-w-0 flex-col items-center gap-2 text-center">
      <div className="illo w-full max-w-[260px]" dangerouslySetInnerHTML={{ __html: art[name] }} />
      {children && <figcaption className="text-sm text-ink-2">{children}</figcaption>}
    </figure>
  );
}
