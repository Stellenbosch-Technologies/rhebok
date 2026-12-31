export function WhatConnectingWrites() {
  return (
    <p className="base-note base-quiet agent-note">
      rhebok writes only its own entry in the config of an agent. It keeps the file as it was beside it, with <code>.rhebok-bak</code> at the end of the name. It never changes a file that it cannot read.
    </p>
  );
}

export function WhatHermesKeeps() {
  return (
    <p className="base-note base-quiet agent-note">
      If you changed the rhebok plugin in the Hermes folder, rhebok first moves your version to <code>rhebok-plugin-backups</code> in that folder.
    </p>
  );
}
