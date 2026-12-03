// No assistants connected, from Illos.dev (https://illos.dev/library/interface/no-assistants).
// One SVG, no runtime: it plays once when it scrolls into view, holds its final frame, loops while hovered, and finishes its cycle when the pointer leaves.
import { useEffect, useRef, type CSSProperties } from "react";

const SVG = `<svg class="if-no-assistants" xmlns="http://www.w3.org/2000/svg" width="720" height="460" viewBox="0 0 720 460" fill="none" stroke="#d6d6d9" role="img" aria-labelledby="if-no-assistants-t" aria-describedby="if-no-assistants-d" data-illos="flat/no-assistants" data-illos-id="b522a0dd3758"><!-- Illos.dev illustration "No assistants connected" (flat/no-assistants), ID b522a0dd3758. License: https://illos.dev/license -->
<title id="if-no-assistants-t">No assistants connected</title>
<desc id="if-no-assistants-d">An AI tool and the list of connected assistants. A cursor revokes the assistant, pastes the server URL into the tool and connects it again, and the assistant rejoins the list with its live dot on.</desc>
<style>@scope (svg.if-no-assistants) {
:scope{--_ground:#ffffff;--_ink:#2a2a2a;--_accent:#1daf9c;--_if-surface:#f7f7f8;--_if-raised:#ffffff;--_if-line:#d6d6d9;--_if-muted:#9a9aa0;--_if-bar:#e6e6e8;--_if-accent-fill:#e4fbf8;--_if-accent-mid:#84ebdd;--_if-cursor:#ffffff;--_if-cursor-edge:#2a2a2a;--_if-shadow:#2a2a2a}
@media (prefers-color-scheme: dark){:scope{--_ground:#101112;--_ink:#dadadc;--_accent:#3fdec9;--_if-surface:#1a1b1d;--_if-raised:#1f2023;--_if-line:#34363b;--_if-muted:#7c7d84;--_if-bar:#2a2b2f;--_if-accent-fill:#0f2e2a;--_if-accent-mid:#178c7d;--_if-cursor:#e9e9ea;--_if-cursor-edge:#101112;--_if-shadow:#101112}}
:scope{--_if-accent-auto-fill:color-mix(in oklab, var(--illos-accent) 12%, var(--illos-ground, var(--_ground)));--_if-accent-auto-mid:color-mix(in oklab, var(--illos-accent) 55%, var(--illos-ground, var(--_ground)))}
:scope{stroke:none}
@keyframes if-no-assistants_cursor{0%{transform:translate(652px,300px)}5.797%{transform:translate(652px,300px);animation-timing-function:cubic-bezier(0.77,0,0.175,1)}17.971%{transform:translate(556px,270px)}31.884%{transform:translate(556px,270px);animation-timing-function:cubic-bezier(0.77,0,0.175,1)}43.478%{transform:translate(480px,142px)}53.623%{transform:translate(480px,142px);animation-timing-function:cubic-bezier(0.77,0,0.175,1)}65.217%{transform:translate(565px,142px)}68.116%{transform:translate(565px,142px);animation-timing-function:cubic-bezier(0.77,0,0.175,1)}91.304%{transform:translate(652px,300px)}100%{transform:translate(652px,300px)}}
.cur-move{transform:translate(652px,300px);animation:if-no-assistants_cursor 3.45s linear}
@keyframes if-no-assistants_press{0%{transform:scale(1)}17.971%{transform:scale(1);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}20.29%{transform:scale(0.88);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}26.087%{transform:scale(1)}43.478%{transform:scale(1);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}45.797%{transform:scale(0.88);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}51.594%{transform:scale(1)}65.217%{transform:scale(1);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}67.536%{transform:scale(0.88);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}73.333%{transform:scale(1)}100%{transform:scale(1)}}
.cur-press{transform:scale(1);animation:if-no-assistants_press 3.45s linear}
@keyframes if-no-assistants_revoke{0%{transform:scale(1)}17.971%{transform:scale(1);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}20.29%{transform:scale(0.97);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}27.536%{transform:scale(1)}100%{transform:scale(1)}}
.revoke{transform-box:fill-box;transform-origin:50% 50%;transform:scale(1);animation:if-no-assistants_revoke 3.45s linear}
@keyframes if-no-assistants_connect{0%{transform:scale(1)}65.217%{transform:scale(1);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}67.536%{transform:scale(0.97);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}74.783%{transform:scale(1)}100%{transform:scale(1)}}
.connect{transform-box:fill-box;transform-origin:50% 50%;transform:scale(1);animation:if-no-assistants_connect 3.45s linear}
@keyframes if-no-assistants_row{0%{opacity:1;transform:scale(1)}20.87%{opacity:1;transform:scale(1);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}28.986%{opacity:0;transform:scale(0.97)}69.565%{opacity:0;transform:scale(0.92);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}79.71%{opacity:1;transform:scale(1)}100%{opacity:1;transform:scale(1)}}
.row{transform-box:fill-box;transform-origin:50% 50%;opacity:1;transform:scale(1);animation:if-no-assistants_row 3.45s linear}
@keyframes if-no-assistants_live{0%{opacity:1;transform:scale(1)}20.87%{opacity:1;transform:scale(1)}21.739%{opacity:0;transform:scale(0.6)}79.71%{opacity:0;transform:scale(0.6);animation-timing-function:cubic-bezier(0.23,1,0.32,1)}86.957%{opacity:1;transform:scale(1)}100%{opacity:1;transform:scale(1)}}
.live{transform-box:fill-box;transform-origin:50% 50%;opacity:1;transform:scale(1);animation:if-no-assistants_live 3.45s linear}
@keyframes if-no-assistants_slot{0%{opacity:0}26.087%{opacity:0;animation-timing-function:cubic-bezier(0.23,1,0.32,1)}33.333%{opacity:1}68.116%{opacity:1;animation-timing-function:cubic-bezier(0.23,1,0.32,1)}73.913%{opacity:0}100%{opacity:0}}
.slot{opacity:0;animation:if-no-assistants_slot 3.45s linear}
@keyframes if-no-assistants_url{0%{opacity:1}20.87%{opacity:1;animation-timing-function:cubic-bezier(0.23,1,0.32,1)}27.536%{opacity:0}46.377%{opacity:0;animation-timing-function:cubic-bezier(0.23,1,0.32,1)}52.174%{opacity:1}100%{opacity:1}}
.url{opacity:1;animation:if-no-assistants_url 3.45s linear}
*{animation-iteration-count:1!important;animation-fill-mode:both!important;animation-play-state:var(--illos-play,running)!important}
@media (prefers-reduced-motion: reduce){*{animation:none!important}}
}
</style>
<path d="M138.4,60 H581.6 C626.75,60 636,69.25 636,114.4 V345.6 C636,390.75 626.75,400 581.6,400 H138.4 C93.25,400 84,390.75 84,345.6 V114.4 C84,69.25 93.25,60 138.4,60 Z" fill="var(--illos-if-raised,var(--_if-raised))" stroke="var(--illos-if-line,var(--_if-line))" stroke-width="2"/><path d="M151.2,100 H158.8 C181.38,100 186,104.62 186,127.2 V134.8 C186,157.38 181.38,162 158.8,162 H151.2 C128.62,162 124,157.38 124,134.8 V127.2 C124,104.62 128.62,100 151.2,100 Z" fill="var(--illos-if-surface,var(--_if-surface))" stroke="var(--illos-if-bar,var(--_if-bar))" stroke-width="2"/><g data-icon="AiBrain01" transform="translate(135,111) scale(1.6667)" fill="none"><path d="M7 4.5C5.34315 4.5 4 5.84315 4 7.5C4 8.06866 4.15822 8.60037 4.43304 9.0535C3.04727 9.31855 2 10.537 2 12C2 13.463 3.04727 14.6814 4.43304 14.9465M7 4.5C7 3.11929 8.11929 2 9.5 2C10.8807 2 12 3.11929 12 4.5V19.5C12 20.8807 10.8807 22 9.5 22C8.11929 22 7 20.8807 7 19.5C5.34315 19.5 4 18.1569 4 16.5C4 15.9313 4.15822 15.3996 4.43304 14.9465M7 4.5C7 5.31791 7.39278 6.04408 8 6.50018M4.43304 14.9465C4.78948 14.3588 5.34207 13.9032 6 13.6707" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.2"/><path d="M17 19.4999C18.6569 19.4999 20 18.1567 20 16.4999C20 15.9312 19.8418 15.3995 19.567 14.9464C20.9527 14.6813 22 13.4629 22 11.9999C22 10.5369 20.9527 9.31843 19.567 9.05338M17 19.4999C17 20.8806 15.8807 21.9999 14.5 21.9999C13.1193 21.9999 12 20.8806 12 19.4999L12 4.49988C12 3.11917 13.1193 1.99988 14.5 1.99988C15.8807 1.99988 17 3.11917 17 4.49988C18.6569 4.49988 20 5.84302 20 7.49988C20 8.06854 19.8418 8.60024 19.567 9.05338M17 19.4999C17 18.682 16.6072 17.9558 16 17.4997M19.567 9.05338C19.2105 9.64109 18.6579 10.0966 18 10.3292" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.2"/></g><path d="M239,100 H489 C514.73,100 520,105.27 520,131 V131 C520,156.73 514.73,162 489,162 H239 C213.27,162 208,156.73 208,131 V131 C208,105.27 213.27,100 239,100 Z" fill="var(--illos-if-raised,var(--_if-raised))" stroke="var(--illos-if-line,var(--_if-line))" stroke-width="2"/><g data-icon="Link01" transform="translate(226,117) scale(1.1667)" fill="none"><path d="M9.14339 10.691L9.35031 10.4841C11.329 8.50532 14.5372 8.50532 16.5159 10.4841C18.4947 12.4628 18.4947 15.671 16.5159 17.6497L13.6497 20.5159C11.671 22.4947 8.46279 22.4947 6.48405 20.5159C4.50532 18.5372 4.50532 15.329 6.48405 13.3503L6.9484 12.886" stroke="var(--illos-if-muted,var(--_if-muted))" stroke-linecap="round" stroke-width="1.714"/><path d="M17.0516 11.114L17.5159 10.6497C19.4947 8.67095 19.4947 5.46279 17.5159 3.48405C15.5372 1.50532 12.329 1.50532 10.3503 3.48405L7.48405 6.35031C5.50532 8.32904 5.50532 11.5372 7.48405 13.5159C9.46279 15.4947 12.671 15.4947 14.6497 13.5159L14.8566 13.309" stroke="var(--illos-if-muted,var(--_if-muted))" stroke-linecap="round" stroke-width="1.714"/></g><rect data-pill="" x="268" y="124" width="150" height="14" rx="7" fill="var(--illos-if-bar,var(--_if-bar))" stroke="none" class="url"/><g class="connect"><path d="M561.2,100 H568.8 C591.38,100 596,104.62 596,127.2 V134.8 C596,157.38 591.38,162 568.8,162 H561.2 C538.62,162 534,157.38 534,134.8 V127.2 C534,104.62 538.62,100 561.2,100 Z" fill="var(--illos-if-surface,var(--_if-surface))" stroke="var(--illos-if-bar,var(--_if-bar))" stroke-width="2"/><g data-icon="Plug01" transform="translate(545,111) scale(1.6667)" fill="none"><path d="M15.5 2V6M8.5 6V2" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.2"/><path d="M6.00446 7.61331C5.93719 6.74273 6.63957 6 7.53014 6H16.4699C17.3604 6 18.0628 6.74273 17.9955 7.61331L17.8117 9.99197C17.6796 11.7019 17.1011 13.3498 16.132 14.7773L15.5312 15.6622C14.9638 16.4979 14.0077 17 12.9838 17H11.0162C9.99228 17 9.03617 16.4979 8.46881 15.6622L7.86803 14.7773C6.89885 13.3498 6.32041 11.7019 6.18827 9.99197L6.00446 7.61331Z" stroke="var(--illos-ink,var(--_ink))" stroke-width="1.2"/><path d="M12 17V22" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.2"/><path d="M11 9H13" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.2"/></g></g><path d="M124 192H596" fill="none" stroke="var(--illos-if-line,var(--_if-line))" stroke-width="2"/><g class="slot"><path d="M164,224 H556 C589.2,224 596,230.8 596,264 V264 C596,297.2 589.2,304 556,304 H164 C130.8,304 124,297.2 124,264 V264 C124,230.8 130.8,224 164,224 Z" fill="none" stroke="var(--illos-if-line,var(--_if-line))" stroke-width="2" stroke-dasharray="14 11"/><g data-icon="Plug01" transform="translate(343,247) scale(1.4167)" fill="none"><path d="M15.5 2V6M8.5 6V2" stroke="var(--illos-if-muted,var(--_if-muted))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.412"/><path d="M6.00446 7.61331C5.93719 6.74273 6.63957 6 7.53014 6H16.4699C17.3604 6 18.0628 6.74273 17.9955 7.61331L17.8117 9.99197C17.6796 11.7019 17.1011 13.3498 16.132 14.7773L15.5312 15.6622C14.9638 16.4979 14.0077 17 12.9838 17H11.0162C9.99228 17 9.03617 16.4979 8.46881 15.6622L7.86803 14.7773C6.89885 13.3498 6.32041 11.7019 6.18827 9.99197L6.00446 7.61331Z" stroke="var(--illos-if-muted,var(--_if-muted))" stroke-width="1.412"/><path d="M12 17V22" stroke="var(--illos-if-muted,var(--_if-muted))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.412"/><path d="M11 9H13" stroke="var(--illos-if-muted,var(--_if-muted))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.412"/></g></g><g class="row"><path d="M164,224 H556 C589.2,224 596,230.8 596,264 V264 C596,297.2 589.2,304 556,304 H164 C130.8,304 124,297.2 124,264 V264 C124,230.8 130.8,224 164,224 Z" fill="var(--illos-if-raised,var(--_if-raised))" stroke="var(--illos-if-line,var(--_if-line))" stroke-width="2"/><path d="M161.2,242 H166.8 C182.74,242 186,245.26 186,261.2 V266.8 C186,282.74 182.74,286 166.8,286 H161.2 C145.26,286 142,282.74 142,266.8 V261.2 C142,245.26 145.26,242 161.2,242 Z" fill="var(--illos-if-surface,var(--_if-surface))" stroke="var(--illos-if-bar,var(--_if-bar))" stroke-width="2"/><g data-icon="Bot" transform="translate(150,250) scale(1.1667)" fill="none"><path d="M13 7H11C8.19108 7 6.78661 7 5.77772 7.67412C5.34096 7.96596 4.96596 8.34096 4.67412 8.77772C4 9.78661 4 11.1911 4 14C4 16.8089 4 18.2134 4.67412 19.2223C4.96596 19.659 5.34096 20.034 5.77772 20.3259C6.78661 21 8.19108 21 11 21H13C15.8089 21 17.2134 21 18.2223 20.3259C18.659 20.034 19.034 19.659 19.3259 19.2223C20 18.2134 20 16.8089 20 14C20 11.1911 20 9.78661 19.3259 8.77772C19.034 8.34096 18.659 7.96596 18.2223 7.67412C17.2134 7 15.8089 7 13 7Z" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.714"/><path d="M4 14H2" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.714"/><path d="M10 17H14" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.714"/><path d="M22 14H20" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.714"/><path d="M15 11V13" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.714"/><path d="M9 11V13" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.714"/><path d="M12 7C12 5.11438 12 4.17157 11.4142 3.58579C10.8284 3 9.88562 3 8 3" stroke="var(--illos-ink,var(--_ink))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.714"/></g><rect data-pill="" x="204" y="246" width="140" height="14" rx="7" fill="var(--illos-if-bar,var(--_if-bar))" stroke="none"/><rect data-pill="" x="204" y="268" width="88" height="14" rx="7" fill="var(--illos-if-bar,var(--_if-bar))" stroke="none"/><circle cx="504" cy="264" r="8" fill="var(--illos-if-bar,var(--_if-bar))" stroke="none"/><circle class="live" cx="504" cy="264" r="8" fill="var(--illos-accent,var(--_accent))" stroke="none"/><g class="revoke"><path d="M553.2,242 H558.8 C574.74,242 578,245.26 578,261.2 V266.8 C578,282.74 574.74,286 558.8,286 H553.2 C537.26,286 534,282.74 534,266.8 V261.2 C534,245.26 537.26,242 553.2,242 Z" fill="var(--illos-if-surface,var(--_if-surface))" stroke="var(--illos-if-bar,var(--_if-bar))" stroke-width="2"/><g data-icon="Cancel01" transform="translate(542,250) scale(1.1667)" fill="none"><path d="M18 6L6.00081 17.9992M17.9992 18L6 6.00085" stroke="var(--illos-if-muted,var(--_if-muted))" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.714"/></g></g></g><g class="cur-move"><g class="cur-press"><g data-icon="Cursor01" transform="translate(-15.19,-4) scale(2)" fill="var(--illos-if-cursor,var(--_if-cursor))"><path d="M5.10772 14.3857L5.58594 7.91256C5.61875 7.46854 5.64642 7.05187 5.67232 6.66186C5.85017 3.98379 5.94481 2.55876 7.04807 2.10979C8.15132 1.66082 9.2022 2.61969 11.1771 4.42168C11.4647 4.68413 11.772 4.96446 12.1018 5.26093L16.9102 9.58273C18.2626 10.7983 18.9389 11.4062 18.9934 11.9885C19.0309 12.3882 18.9067 12.7862 18.6489 13.0924C18.2733 13.5385 17.3734 13.6473 15.5737 13.8647C14.8156 13.9563 14.4365 14.0021 14.2073 14.2038C14.0479 14.344 13.9376 14.5321 13.8925 14.7404C13.8277 15.0399 13.9707 15.3964 14.2567 16.1095L15.7394 19.8058C15.9107 20.2328 15.9963 20.4464 15.995 20.6429C15.9932 20.9078 15.8865 21.1609 15.6986 21.3462C15.5591 21.4837 15.3471 21.57 14.9232 21.7425C14.4993 21.915 14.2873 22.0013 14.0921 22C13.8292 21.9982 13.5778 21.8907 13.3939 21.7015C13.2574 21.561 13.1717 21.3475 13.0004 20.9204L11.5177 17.2241C11.2317 16.5111 11.0887 16.1545 10.8355 15.9844C10.6595 15.8662 10.4503 15.8081 10.239 15.8187C9.935 15.834 9.63074 16.0663 9.02224 16.5308C7.57763 17.6337 6.85532 18.1851 6.27746 18.1269C5.88085 18.0871 5.51701 17.8877 5.26831 17.574C4.90595 17.1169 4.9732 16.2065 5.10772 14.3857Z" stroke="var(--illos-if-cursor-edge,var(--_if-cursor-edge))" stroke-linejoin="round" stroke-width="1"/></g></g></g>
</svg>`;

export function IllosNoAssistants({ className, style }: { className?: string; style?: CSSProperties }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const host = ref.current;
    if (!host) return;
    const parsed = new DOMParser().parseFromString(SVG, "image/svg+xml");
    const svgEl = parsed.documentElement;
    if (svgEl && svgEl.tagName.toLowerCase() === "svg") {
      host.replaceChildren(document.importNode(svgEl, true));
    }
    const stop = playOnce(host);
    return () => {
      stop?.();
      host.replaceChildren();
    };
  }, []);
  return <div ref={ref} className={className} style={{ "--illos-play": "paused", ...style } as CSSProperties} />;
}

/** Waits until half of it is in view, lets it play once, loops while hovered, and finishes its cycle when the pointer leaves. */
function playOnce(host: HTMLElement): () => void {
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return () => {};
  let started = false;
  const animations = () => host.getAnimations({ subtree: true });
  const play = () => {
    if (!started) {
      started = true;
      host.style.setProperty("--illos-play", "running");
      return;
    }
    if (animations().some((a) => a.playState === "running")) return;
    for (const a of animations()) {
      a.currentTime = 0; // seek only: play() takes a CSS animation out of CSS control, and --illos-play: paused stops working
    }
  };
  let wasOut = true;
  const io = new IntersectionObserver(
    (entries) => {
      const inView = entries.some((e) => e.isIntersecting);
      if (inView && wasOut) play();
      wasOut = !inView;
    },
    { threshold: 0.5 },
  );
  io.observe(host);
  const hover = window.matchMedia("(hover: hover) and (pointer: fine)").matches;
  let hovering = false;
  let waiting = false;
  const loop = () => {
    if (waiting) return;
    const list = animations();
    if (!list.length) return;
    waiting = true;
    // Every step waits for a frame, so a run of instantly finished animations costs one restart per frame, never a spin.
    Promise.all(list.map((a) => a.finished)).then(
      () =>
        requestAnimationFrame(() => {
          waiting = false;
          if (!hovering) return; // the pointer left: hold the final frame
          for (const a of animations()) {
            a.currentTime = 0; // seek only: play() takes a CSS animation out of CSS control, and --illos-play: paused stops working
          }
          loop();
        }),
      () =>
        requestAnimationFrame(() => {
          waiting = false; // an animation was cancelled: pick the loop back up while the pointer is still over it
          if (hovering) loop();
        }),
    );
  };
  const onEnter = () => {
    hovering = true;
    play(); // starts it if it has not played; otherwise replays, never cutting into a running cycle
    loop();
  };
  const onLeave = () => {
    hovering = false;
  };
  if (hover) {
    host.addEventListener("mouseenter", onEnter);
    host.addEventListener("mouseleave", onLeave);
  }
  return () => {
    hovering = false;
    io.disconnect();
    if (hover) {
      host.removeEventListener("mouseenter", onEnter);
      host.removeEventListener("mouseleave", onLeave);
    }
  };
}
