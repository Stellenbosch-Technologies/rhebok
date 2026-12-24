# Memory

**A memory write decides while it holds the lock.** `MemoryRepository::write`
takes the lock and only then reads the memories the decision depends on. A
check made before the lock is only a shortcut. An id that is not found is
looked up again under the lock, because the pack is briefly missing while
another process swaps it in. Before this, two processes could both save nearly
the same lesson. `tests/it/memory_concurrency.rs` pins
it.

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
