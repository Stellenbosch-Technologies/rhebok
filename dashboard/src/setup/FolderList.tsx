import { EMPTY } from "../drawings";
import { Path } from "../integrations/Path";
import { Press } from "../Press";

function NoFolders() {
  return (
    <div className="base-empty">
      <div className="base-empty-art" aria-hidden="true" dangerouslySetInnerHTML={EMPTY} />
      <div className="base-empty-words">
        <h3 className="base-part">No folder is picked yet</h3>
        <p>Add the folder where you keep your notes. rhebok only reads it, and changes nothing in it.</p>
      </div>
    </div>
  );
}

export function FolderList({ folders, locked, onRemove }: { folders: string[]; locked: boolean; onRemove: (place: number) => void }) {
  return (
    <div data-testid="setup-folders">
      {folders.length === 0 ? <NoFolders /> : (
        <ul className="rows" aria-label="Folders to index">
          {folders.map((folder, place) => (
            <li key={`${place}:${folder}`} className="setup-folder" data-item={folder}>
              <code><Path>{folder}</Path></code>
              <Press look="text" isOff={locked} onPress={() => onRemove(place)}>Remove<span className="unseen"> {folder}</span></Press>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
