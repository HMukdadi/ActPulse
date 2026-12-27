import { useEffect, useState } from "react";
import text from "../CHANGELOG.md?raw";
import { useApi } from "./api";
import { parse, since, type News } from "./changelog";

const all = parse(text);

/** What the installed version changed. */
export const newsOf = (version: string) => since(all, null, version)[0]?.bullets ?? [];

export const Bullets = ({ bullets }: { bullets: string[] }) => (
  <ul className="bullets">{bullets.map((bullet) => <li key={bullet}>{bullet}</li>)}</ul>
);

/** Shown once after an update, with the versions that were skipped. */
export function WhatsNew() {
  const api = useApi();
  const [news, setNews] = useState<News[]>([]);
  useEffect(() => {
    let stopped = false;
    void Promise.all([api.updatedFrom(), api.appVersion()]).then(([updated, version]) => {
      if (updated && !stopped) setNews(since(all, updated.from, version));
    });
    return () => { stopped = true; };
  }, [api]);

  if (news.length === 0) return null;
  return (
    <section className="banner news">
      {news.map(({ version, bullets }) => (
        <div key={version}>
          <h2>What's new in {version}</h2>
          <Bullets bullets={bullets} />
        </div>
      ))}
      <button className="btn" onClick={() => { setNews([]); void api.newsSeen(); }}>Got it</button>
    </section>
  );
}
