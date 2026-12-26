import { useApi } from "../api";
import { useShownData } from "./useShownData";

const EVERY = 2 * 60_000;

/** The open pull requests. Nothing is asked until the watched repositories are known. */
export function usePulls(active: boolean, watched: string[]) {
  const api = useApi();
  // The repositories are the key, so a change to them asks at once.
  const { data: pulls, error, reload } = useShownData(api.listPulls, active, watched.join("\n"), EVERY);
  return { pulls, error, reload };
}
