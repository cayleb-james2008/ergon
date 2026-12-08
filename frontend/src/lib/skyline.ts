import { useEffect, useState } from "react";

const KEY = "ergon-skyline";
const EVENT = "ergon-skyline-change";

/** The animated skyline on Today is on unless the person turns it off in Settings. */
export function useSkyline(): [boolean, (on: boolean) => void] {
  const read = () => window.localStorage.getItem(KEY) !== "0";
  const [on, setOn] = useState(read);
  useEffect(() => {
    const sync = () => setOn(read());
    window.addEventListener(EVENT, sync);
    window.addEventListener("storage", sync);
    return () => {
      window.removeEventListener(EVENT, sync);
      window.removeEventListener("storage", sync);
    };
  }, []);
  return [on, (next) => {
    window.localStorage.setItem(KEY, next ? "1" : "0");
    window.dispatchEvent(new Event(EVENT));
  }];
}
