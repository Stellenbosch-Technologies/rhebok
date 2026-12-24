# Memory

**A memory write decides while it holds the lock.** `MemoryRepository::write`
takes the lock and only then reads the memories the decision depends on. A
check made before the lock is only a shortcut. An id that is not found is
looked up again under the lock, because the pack is briefly missing while
another process swaps it in. Before this, two processes could both save nearly
the same lesson. `tests/it/memory_concurrency.rs` pins
it.

**A write never touches the live store.** lbug can leave a write-ahead log it
cannot read when the process is killed, and then no open succeeds. So every
write goes through `StoreDraft`: copy `db` to `db.new`, change and pack the
copy, then swap `db` and `pack` in by rename. Never call `IndexWriter::open` on
`store_dir`. A process killed between the two renames of a swap leaves only
`db.old` or `pack.old`; `acquire_lock` puts it back before anything else
runs, and a reader without the lock reads it in place. A store that is
already unreadable is refilled by `rhebok memory rebuild` from the pack, and
the unreadable copy is kept as `db.unreadable-<time>`.
`tests/it/memory_safety.rs` pins all of this, with real kills.

**A memory's text is `memory_text`, not the text of a chunk.** The chunker
splits a memory at its headings, so a pack row holds one section of it. Every
memory row also carries the whole text. A pack without it comes from an older
version: `list` joins its sections, and the next write or `rhebok index`
republishes it from the store.

**A near duplicate counts only within its own scope.** Global memories replace
global ones, and a project's memories replace that project's. Two folders of
one configured project are the same scope.

**Lessons say who saved them, and none claims the user's authority.**
`rhebok_save_memory` lets the agent write lessons itself. So the SessionStart
`<rhebok-lessons>` block (`LESSONS_HEADER` in `application/queries/show_lessons.rs`) says the
lessons were saved in earlier sessions, are to be weighed as guidance, and
that the user's current instructions take precedence. Each lesson is one
escaped line that names its origin: `saved by the user`, `saved by Claude` or
`distilled from a session` (`saved_by`). The context block's memory line
carries the same origin. A lesson that kept its line breaks could forge a
second lesson line that claims the user saved it
(`a_lesson_cannot_forge_a_second_lesson_line_that_claims_the_users_authority`,
`tests/it/memory.rs`). `[memory] min_confidence` (default 80) is checked when
a memory is read as well as when it is written: `meets_confidence_floor`
leaves a memory Claude saved below the floor out of the lessons block, which
says how many it held back, and out of every retrieval through the memory
pack. That covers memories saved before the floor was raised. Memories the
user saved or distillation wrote are never held back, and `rhebok memory
list` still shows all of them.
`a_memory_claude_saved_below_the_confidence_floor_is_not_retrieved`
(`tests/it/retrieve_memory.rs`) pins the read-time floor.
