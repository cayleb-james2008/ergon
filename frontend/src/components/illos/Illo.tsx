// Illos "Isometric" theme (https://illos.dev/license). One theme app-wide; the licence comment stays in each SVG.
import notifications from "./notifications.svg?raw";
import uploads from "./uploads.svg?raw";
import recordDrawers from "./record-drawers.svg?raw";
import "./illos.css";

const art = { inbox: notifications, done: recordDrawers, team: uploads };

/** Empty state: a picture and at most one short line. */
export function Illo({ name, children }: { name: keyof typeof art; children?: string }) {
  return (
    <figure className="flex min-w-0 flex-col items-center gap-1 text-center">
      <div className="illo w-full max-w-[220px]" dangerouslySetInnerHTML={{ __html: art[name] }} />
      {children && <figcaption className="text-sm text-ink-2">{children}</figcaption>}
    </figure>
  );
}
