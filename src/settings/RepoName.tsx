/** A repository's name, with its owner underneath. */
export function RepoName({ repo }: { repo: string }) {
  const [owner, name] = repo.split("/");
  return (
    <span className="what">
      <b>{name ?? owner}</b>
      {name && <span>{owner}</span>}
    </span>
  );
}
