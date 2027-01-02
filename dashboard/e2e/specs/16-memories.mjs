import { assert, clickButton, openTab, reloadPage, waitForText } from "../helpers.mjs";
import { answerInstead, CRANE, focused, indexHarbour } from "../harbour.mjs";
import { assertPlain } from "../measure.mjs";

export const fresh = true;
export const allowErrors = [/status of 400/, /status of 404/, /status of 502/, /status of 503/];

const EDITOR = ".memory-editor";
const TEXT = `${EDITOR} textarea`;
const HORN = "The fog horn on the south pier sounds twice every minute.";
const DAY = Date.UTC(2026, 10, 3, 12) / 1000;

const memory = (id, kind, text, more = {}, project_name = null) => ({
  id, uri: `memory://x/${id}/1`, doc_id: id, title: text.slice(0, 40), text, project_name,
  facts: { kind, created: DAY, project: null, origin: "user", confidence: 100, session: null, ...more },
});

const SOME = [
  memory("m1", "lesson", "Ask the pilot before you move a ship.\nThe second line is not shown in the list."),
  memory("m2", "fact", "The crane was built in 1931.", { project: "/work/harbour", created: DAY - 86400 }, "harbour"),
  memory("m3", "episode", "The light on the east pier was repaired, because it went out in the storm.", { origin: "distill", session: "s-42", created: DAY - 2 * 86400 }),
  memory("m4", "lesson", "اسأل الربان قبل أن تحرك السفينة", { project: "/work/a-very-long-folder-name-for-a-project-that-nobody-shortened/and-another-long-one", created: DAY - 3 * 86400 }),
];

const json = (body, status = 200) => ({ status, contentType: "application/json", body: JSON.stringify(body) });
const lists = (memories) => async () => json({ memories, unavailable: null });
const many = Array.from({ length: 40 }, (_, i) => memory(`n${i}`, "fact", `Memory number ${i} of the harbour`, { created: DAY - i }));

const rows = (page) => page.$$eval("[data-memory]", (all) => all.map((el) => el.innerText));
const editor = (page) => page.$eval(EDITOR, (el) => el.innerText);
const status = (page) => page.$$eval(".memories > [role=status], .memory-news", (all) => all.map((el) => el.innerText).join(""));
const openMemory = (page, id) => page.$eval(`[data-memory="${id}"]`, (el) => el.click());
const isShown = (page, selector) => page.$eval(selector, (el) => el.checkVisibility());

const editorTitle = (page) => page.$eval("#memory-editor-title", (el) => el.innerText);
const places = (page) => page.$$eval("select[aria-label=Project] option", (all) => all.map((el) => el.innerText));

function heldBack(body) {
  const asked = { times: 0 };
  asked.answer = async () => {
    asked.times += 1;
    await new Promise((resolve) => (asked.letGo = resolve));
    return json(body);
  };
  return asked;
}

async function pressWithTheKeyboard(page, name, within = EDITOR) {
  const button = await page.waitForSelector(`xpath/.//*[contains(@class, "${within.slice(1)}")]//button[normalize-space()="${name}"]`);
  await button.focus();
  await page.keyboard.press("Enter");
}

async function askToDelete(page, id) {
  await openMemory(page, id);
  await pressWithTheKeyboard(page, "Delete");
  await waitForText(page, "It is saved nowhere else, so you cannot undo this.");
}

async function openWith(page, memories, answers = {}) {
  await answerInstead(page, { "/api/memories": lists(memories), ...answers });
  await reloadPage(page);
  await openTab(page, "Memories");
  await page.waitForSelector(memories.length ? "[data-memory]" : ".base-empty");
}

export const tests = {
  "with nothing saved the page says what a memory is, and the first one can be written": async ({ page, sandbox }) => {
    await indexHarbour(sandbox);
    const { memories } = await (await fetch(`${sandbox.url}/api/memories`)).json();
    for (const { id } of memories) await sandbox.run("memory", "forget", id);
    await reloadPage(page);
    await openTab(page, "Memories");
    await waitForText(page, "Nothing is saved yet");
    await waitForText(page, "In a terminal, rhebok memory add saves one too.");
    await assertPlain(page, "Memories with nothing saved");
    await clickButton(page, "New memory");
    assert((await focused(page)) === "New memory" && (await page.evaluate(() => document.activeElement.tagName)) === "H2", `the keyboard is in the editor: ${await focused(page)}`);
    await page.type(TEXT, CRANE);
    await clickButton(page, "Save");
    await waitForText(page, "The memory is saved", 30_000);
    assert((await rows(page)).length === 1 && (await rows(page))[0].startsWith(CRANE), `the list: ${await rows(page)}`);
    assert((await editor(page)).startsWith("Change this lesson"), await editor(page));
  },

  "each memory shows its words first, then its kind, its project and its day": async ({ page }) => {
    await openWith(page, SOME);
    const shown = (await rows(page)).map((row) => row.replace(/\n+/g, "\n"));
    assert(shown[0] === "Ask the pilot before you move a ship.\nLesson, for every project, 3 Nov 2026", shown[0]);
    assert(shown[1] === "The crane was built in 1931.\nFact, for harbour, 2 Nov 2026", shown[1]);
    assert(shown[2].endsWith("\nPast session, for every project, 1 Nov 2026"), shown[2]);
    await assertPlain(page, "the list of memories");
  },

  "the filters narrow the list down, and the page says how many are left": async ({ page }) => {
    await openWith(page, SOME);
    const left = async (words) => {
      await waitForText(page, words);
      return (await page.$$eval("[data-memory]", (all) => all.map((el) => el.dataset.memory))).join();
    };
    await clickButton(page, "Lessons");
    assert((await left("2 of 4 memories")) === "m1,m4", "only the lessons are left");
    await clickButton(page, "All");
    await page.select("select[aria-label=Project]", "/work/harbour");
    assert((await left("1 of 4 memories")) === "m2", "only the memory of that project is left");
    await page.select("select[aria-label=Project]", "all");
    await page.type("input[type=search]", "PIER");
    assert((await left("1 of 4 memories")) === "m3", "only the memory with that word is left");
    await page.type("input[type=search]", "x");
    assert((await left("0 of 4 memories")) === "", "nothing is left");
  },

  "what you typed is not lost without a question": async ({ page }) => {
    await openWith(page, SOME);
    await openMemory(page, "m2");
    await page.type(TEXT, "!");
    await waitForText(page, "Not saved yet.");
    await openMemory(page, "m1");
    await waitForText(page, "Discard your changes and open “Ask the pilot before you move a ship.");
    assert((await focused(page)) === "Keep editing", `the keyboard is on the safe answer: ${await focused(page)}`);
    await assertPlain(page, "the question before a change is lost");
    await clickButton(page, "Keep editing");
    assert((await page.$eval(TEXT, (el) => el.value)) !== SOME[1].text, "the change is still there");
    await clickButton(page, "Close");
    await clickButton(page, "Discard");
    assert((await page.$(EDITOR)) === null && (await rows(page)).length === 4, "the editor is closed");
  },

  "a memory that is refused says why, beside the buttons": async ({ page }) => {
    let answer = json({ error: "Ollama is not running" }, 503);
    await openWith(page, SOME, { "/api/memory/save": async () => answer });
    await clickButton(page, "New memory");
    await page.type(TEXT, HORN);
    await page.evaluate(() => [...document.querySelectorAll("label")].find((el) => el.innerText.trim() === "One project").click());
    await clickButton(page, "Save");
    await waitForText(page, "Name the folder of the project, or choose “Every project”.");
    await assertPlain(page, "a new memory for one project");
    await page.type("input[aria-label='Folder of the project']", "/work/harbour");
    await clickButton(page, "Save");
    await waitForText(page, "Ollama is not running");
    answer = json({ id: "m1", outcome: "duplicate" });
    await clickButton(page, "Save");
    await waitForText(page, "Nothing was saved");
    assert((await status(page)).includes("What you typed is still in the editor.") && (await page.$eval(TEXT, (el) => el.value)) === HORN, await status(page));
    await clickButton(page, "Open that memory");
    await clickButton(page, "Discard");
    assert((await page.$eval(TEXT, (el) => el.value)) === SOME[0].text, "the memory that says the same is open");
  },

  "a memory that takes the place of another one says so": async ({ page }) => {
    const kept = [...SOME];
    await openWith(page, SOME, {
      "/api/memories": async () => json({ memories: kept, unavailable: null }),
      "/api/memory/save": async () => {
        kept.splice(0, 1, memory("m9", "lesson", HORN, { created: DAY + 9 }));
        return json({ id: "m9", outcome: "replaced", previous_title: "The old horn" });
      },
    });
    await clickButton(page, "New memory");
    await page.type(TEXT, HORN);
    await clickButton(page, "Save");
    await waitForText(page, "The memory is saved, and it replaced another one");
    assert((await status(page)).includes("“The old horn” said nearly the same, so it is gone."), await status(page));
    assert((await rows(page))[0].startsWith(HORN), (await rows(page))[0]);
    await clickButton(page, "Close this message");
    assert((await status(page)) === "", "the message is gone");
  },

  "deleting asks first, and the keyboard goes back to the page": async ({ page }) => {
    let kept = SOME;
    await openWith(page, SOME, {
      "/api/memories": async () => json({ memories: kept, unavailable: null }),
      "/api/memory/delete": async () => {
        kept = SOME.slice(1);
        return json({ id: "m1", title: SOME[0].title });
      },
    });
    await openMemory(page, "m1");
    await page.focus(`${EDITOR} [aria-expanded]`);
    await page.keyboard.press("Enter");
    await waitForText(page, "It is saved nowhere else, so you cannot undo this.");
    await assertPlain(page, "the question before a memory is deleted");
    assert((await focused(page)) === "Keep it", `the keyboard is on the safe answer: ${await focused(page)}`);
    await page.keyboard.press("Enter");
    assert((await focused(page)) === "Delete", `and back where it was: ${await focused(page)}`);
    await page.keyboard.press("Enter");
    await clickButton(page, "Delete it");
    await waitForText(page, " is deleted");
    assert((await rows(page)).length === 3 && (await page.$(EDITOR)) === null, `the list: ${await rows(page)}`);
    assert((await focused(page)) === "New memory", `the keyboard is on the page: ${await focused(page)}`);
  },

  "a memory shows which notes fit it": async ({ page }) => {
    await openWith(page, SOME, { "/api/memory/reach": async () => json({ reach: [0.61, 0.7124].map((relevance) => ({ doc_id: "a", title: "Harbour log 3", uri: "file:///a.md", relevance })) }) });
    await openMemory(page, "m3");
    const facts = await page.$eval(`${EDITOR} dl`, (el) => el.innerText.replace(/\n+/g, " "));
    assert(/^Saved 1 November 2026, \d\d:\d\d Saved by rhebok, from a past session Id m3 Session s-42$/.test(facts), facts);
    await page.focus(`${EDITOR} > .text-button:last-of-type`);
    await page.keyboard.press("Enter");
    await waitForText(page, "Relevance 0.712");
    assert((await focused(page)) === "Notes that fit this memory", `the keyboard is on what came: ${await focused(page)}`);
    assert((await page.$$eval(".memory-near", (rows) => rows.length)) === 1, "a note that fits with two passages stands in the list once");
    await assertPlain(page, "an opened memory");
  },

  "in a narrow window the editor takes the place of the list, and the list comes back where it was": async ({ page }) => {
    await page.setViewport({ width: 390, height: 800 });
    await openWith(page, many);
    await page.$eval("[data-memory=n30]", (el) => el.scrollIntoView({ block: "center" }));
    const at = await page.evaluate(() => window.scrollY);
    await openMemory(page, "n30");
    assert(!(await isShown(page, ".memory-list")) && (await page.evaluate(() => window.scrollY)) === 0, "only the editor is there, from its top");
    assert(!(await editor(page)).includes("Close\n") && (await editor(page)).startsWith("Back to the list"), await editor(page));
    await clickButton(page, "Back to the list");
    const now = await page.evaluate(() => ({ at: window.scrollY, row: document.activeElement.dataset.memory }));
    assert(now.at === at && now.row === "n30", `the list stands where it was, at ${at}: ${JSON.stringify(now)}`);
  },

  "memories that cannot be read say why, and can be asked for again": async ({ page }) => {
    let answer = json({ memories: [], unavailable: "the memory store is damaged; run `rhebok memory rebuild`" });
    await answerInstead(page, { "/api/memories": async () => answer });
    await reloadPage(page);
    await openTab(page, "Memories");
    await waitForText(page, "rhebok could not read your memories");
    await waitForText(page, "rhebok memory rebuild");
    await assertPlain(page, "memories that cannot be read");
    answer = json({ memories: SOME, unavailable: null });
    await clickButton(page, "Try again");
    await page.waitForSelector("[data-memory]");
  },

  "two projects with one name also show their folder": async ({ page }) => {
    await openWith(page, [
      memory("a1", "lesson", "Run the tests of the first one.", { project: "/work/one/api" }, "api"),
      memory("a2", "lesson", "Run the tests of the second one.", { project: "/work/two/api", created: DAY - 1 }, "api"),
      SOME[1],
    ]);
    assert((await places(page)).join("; ") === "All, whatever the project; harbour; api (/work/one/api); api (/work/two/api)", (await places(page)).join("; "));
    const shown = await rows(page);
    assert(shown[0].includes("for api (/work/one/api), ") && shown[1].includes("for api (/work/two/api), ") && shown[2].includes("for harbour, "), shown.join("; "));
    await assertPlain(page, "two projects with one name");
  },

  "a title that is not the start of the text stands with the facts": async ({ page }) => {
    const long = "A rule with a first sentence that is too long for a title of a memory";
    await openWith(page, [{ ...SOME[1], title: "Quay crane service" }, { ...memory("t2", "lesson", long), title: `${long.slice(0, 30)}…` }]);
    const facts = () => page.$eval(`${EDITOR} dl`, (el) => el.innerText.replace(/\n+/g, " "));
    await openMemory(page, "m2");
    assert((await facts()).startsWith("Title Quay crane service Saved "), await facts());
    await openMemory(page, "t2");
    assert((await facts()).startsWith("Saved "), await facts());
  },

  "the notes that fit are asked for again after the text of a memory changed": async ({ page }) => {
    const kept = [...SOME];
    await openWith(page, SOME, {
      "/api/memories": async () => json({ memories: kept, unavailable: null }),
      "/api/memory/save": async (_, request) => {
        kept[2] = { ...SOME[2], text: JSON.parse(request.postData()).text };
        return json({ id: "m3", outcome: "saved" });
      },
      "/api/memory/reach": async () => json({ reach: [{ doc_id: "a", title: "Harbour log 3", uri: "file:///a.md", relevance: 0.7 }] }),
    });
    await openMemory(page, "m3");
    await clickButton(page, "Show the notes that fit this memory");
    await waitForText(page, "Harbour log 3");
    await page.type(TEXT, " It works again.");
    assert((await editor(page)).includes("Harbour log 3"), "typing alone keeps the list");
    await clickButton(page, "Save");
    await waitForText(page, "Your change is saved");
    assert((await page.$(".memory-near")) === null && (await editor(page)).includes("Show the notes that fit this memory"), await editor(page));
  },

  "notes that fit and have one title also show where they are": async ({ page }) => {
    const note = (doc_id, title, uri) => ({ doc_id, title, uri, relevance: 0.7 });
    await openWith(page, SOME, { "/api/memory/reach": async () => json({ reach: [note("a", "README", "/work/one/README.md"), note("b", "README", "/work/two/README.md"), note("c", "Tides", "/work/tides.md")] }) });
    await openMemory(page, "m3");
    await clickButton(page, "Show the notes that fit this memory");
    await waitForText(page, "Relevance");
    const notes = await page.$$eval(".memory-near", (all) => all.map((el) => el.innerText.replace(/\n+/g, " ")));
    assert(notes.join("; ") === "README /work/one/README.md Relevance 0.700; README /work/two/README.md Relevance 0.700; Tides Relevance 0.700", notes.join("; "));
    await assertPlain(page, "two notes with one title");
  },

  "the keyboard stays on Save, also when rhebok refuses or does not answer": async ({ page }) => {
    const kept = [...SOME];
    let answer = async () => json(null, 502);
    await openWith(page, SOME, { "/api/memories": async () => json({ memories: kept, unavailable: null }), "/api/memory/save": () => answer() });
    await openMemory(page, "m1");
    await pressWithTheKeyboard(page, "Save");
    await waitForText(page, "rhebok does not answer.");
    assert((await focused(page)) === "Save", `after no answer: ${await focused(page)}`);
    answer = async () => json({ error: "the store is busy; run `rhebok status`" }, 503);
    await page.keyboard.press("Enter");
    await waitForText(page, "the store is busy; run rhebok status");
    assert((await focused(page)) === "Save", `after a refusal: ${await focused(page)}`);
    answer = async () => json({ id: "m1", outcome: "saved" });
    await page.keyboard.press("Enter");
    await waitForText(page, "The memory is saved");
    assert(!(await status(page)).includes("change"), `nothing was changed: ${await status(page)}`);
    assert((await focused(page)) === "Save", `after a save: ${await focused(page)}`);
    answer = async () => {
      kept[0] = memory("m8", "lesson", "Ask the pilot first.");
      return json({ id: "m8", outcome: "saved" });
    };
    await page.type(TEXT, "!");
    await pressWithTheKeyboard(page, "Save");
    await waitForText(page, "The memory has a new id now: m8.");
    assert((await status(page)).includes("Your change is saved") && (await focused(page)) === "Save", `after a new id: ${await focused(page)}`);
  },

  "while a memory is deleted the buttons are off, and the keyboard stays there when it is refused": async ({ page }) => {
    const slow = heldBack({ id: "m1", title: "x" });
    await openWith(page, SOME, { "/api/memory/delete": slow.answer });
    await askToDelete(page, "m1");
    const red = await page.$eval(".button-danger", (el) => getComputedStyle(el).backgroundColor);
    await pressWithTheKeyboard(page, "Delete it", ".confirm");
    await waitForText(page, "Deleting “");
    const off = await page.$$eval(".confirm button", (all) => all.map((el) => [el.getAttribute("aria-disabled"), getComputedStyle(el).backgroundColor]));
    assert(off.every(([isOff, colour]) => isOff === "true" && colour === off[0][1] && colour !== red), `both are off and look so: ${JSON.stringify(off)}`);
    await assertPlain(page, "a memory while it is deleted", { widths: [390, 1400] });
    await page.keyboard.press("Enter");
    await pressWithTheKeyboard(page, "Save");
    await pressWithTheKeyboard(page, "Keep it", ".confirm");
    assert(slow.times === 1 && (await page.$(".confirm")) !== null, `nothing else happens: ${slow.times}`);
    slow.letGo();
    await waitForText(page, " is deleted");
  },

  "a refusal names what did not happen, whatever you press after it": async ({ page }) => {
    const refuse = (words) => async () => json({ error: words }, 503);
    await openWith(page, SOME, { "/api/memory/delete": refuse("no memory can be deleted now"), "/api/memory/save": refuse("no memory can be saved now") });
    await askToDelete(page, "m1");
    await pressWithTheKeyboard(page, "Delete it", ".confirm");
    await waitForText(page, "Not deleted");
    assert((await focused(page)) === "Delete it", `after a refused delete: ${await focused(page)}`);
    await clickButton(page, "Keep it");
    assert((await editor(page)).includes("Not deleted") && !(await editor(page)).includes("Not saved"), `after Keep it: ${await editor(page)}`);
    await clickButton(page, "Delete");
    await page.$eval(".memory-number", (el) => el.select());
    await page.type(".memory-number", "200");
    await clickButton(page, "Save");
    await waitForText(page, "Confidence must be a whole number from 0 to 100.");
    assert((await editor(page)).includes("Not saved") && !(await editor(page)).includes("Not deleted"), `after a wrong number: ${await editor(page)}`);
    await page.$eval(".memory-number", (el) => el.select());
    await page.type(".memory-number", "20");
    await clickButton(page, "Save");
    await waitForText(page, "no memory can be saved now");
    await clickButton(page, "Delete");
    assert((await editor(page)).includes("Not saved") && !(await editor(page)).includes("Not deleted"), `after Delete: ${await editor(page)}`);
  },

  "a memory that was deleted elsewhere is gone here too, and what you typed is kept": async ({ page }) => {
    let kept = SOME;
    const gone = async () => json({ error: "no memory with id `m1`; run `rhebok memory list`" }, 404);
    const sent = [];
    await openWith(page, SOME, {
      "/api/memories": async () => json({ memories: kept, unavailable: null }),
      "/api/memory/delete": gone,
      "/api/memory/save": async (_, request) => {
        sent.push(JSON.parse(request.postData()));
        return sent.at(-1).id ? gone() : json({ id: "m2", outcome: "saved" });
      },
      "/api/memory/reach": async () => json({ error: "no memory with id `m1`" }),
    });
    const isOpenAndGone = async (page, rowsLeft) => {
      await waitForText(page, "This memory was gone already");
      await page.waitForFunction(() => !document.querySelector("[data-memory=m1]"), { timeout: 5_000 });
      assert((await rows(page)).length === rowsLeft && !(await page.$eval("main", (el) => el.innerText)).includes("no memory with id"), `the page: ${await rows(page)}`);
      return (await page.$(EDITOR)) !== null;
    };
    const openAnew = async () => {
      kept = SOME;
      await reloadPage(page);
      await openTab(page, "Memories");
      await page.waitForSelector("[data-memory]");
      await openMemory(page, "m1");
      kept = SOME.slice(1);
    };

    await openAnew();
    await clickButton(page, "Delete");
    await clickButton(page, "Delete it");
    assert(!(await isOpenAndGone(page, 3)), "after Delete it the editor is closed");
    assert((await focused(page)) === "New memory", `the keyboard is on the page: ${await focused(page)}`);

    await openAnew();
    await clickButton(page, "Show the notes that fit this memory");
    assert(!(await isOpenAndGone(page, 3)), "after the question for notes the editor is closed");

    await openAnew();
    await openTab(page, "Search");
    await openTab(page, "Memories");
    assert(!(await isOpenAndGone(page, 3)), "after you come back the editor is closed");

    await openAnew();
    await page.type(TEXT, "Always. ");
    const typed = await page.$eval(TEXT, (el) => el.value);
    await openTab(page, "Search");
    await openTab(page, "Memories");
    assert(await isOpenAndGone(page, 3), "after you come back with a changed text the editor is open");
    assert((await page.$eval(TEXT, (el) => el.value)) === typed, "the text is kept");

    await openAnew();
    await page.type(TEXT, "Always. ");
    await clickButton(page, "Save");
    assert(await isOpenAndGone(page, 3), "after a save the editor is open");
    assert((await editorTitle(page)) === "New memory" && (await editor(page)).includes("Not saved yet.") && (await status(page)).includes("What you typed is still in the editor."), await editor(page));
    await assertPlain(page, "a memory that is gone");
    await clickButton(page, "Close");
    await waitForText(page, "Discard the new lesson that you were writing and close it?");
    await clickButton(page, "Keep editing");
    await clickButton(page, "Save");
    await waitForText(page, "The memory is saved");
    assert(sent.length === 2 && sent[0].id === "m1" && !("id" in sent[1]) && sent[1].text === typed, `what was sent: ${JSON.stringify(sent)}`);
  },

  "a memory that was changed elsewhere shows its new text, and what you typed is kept": async ({ page }) => {
    const longer = "Ask the pilot and the harbour master before you move a ship.";
    let kept = SOME;
    await openWith(page, SOME, { "/api/memories": async () => json({ memories: kept, unavailable: null }) });
    const comeBack = async (memories) => {
      await openTab(page, "Search");
      kept = memories;
      await openTab(page, "Memories");
      await page.waitForFunction((words) => document.querySelector("[data-memory=m1]").innerText.includes(words), { timeout: 5_000 }, memories[0].text.split("\n")[0]);
    };
    const inTheEditor = () => page.$eval(TEXT, (el) => el.value);
    await openMemory(page, "m1");
    await comeBack([memory("m1", "lesson", longer), ...SOME.slice(1)]);
    await page.waitForFunction((s, words) => document.querySelector(s).value === words, { timeout: 5_000 }, TEXT, longer);
    assert(!(await status(page)).includes("changed elsewhere") && !(await editor(page)).includes("Not saved yet."), await editor(page));

    await page.type(TEXT, " Always.");
    const typed = await inTheEditor();
    await comeBack(SOME);
    await waitForText(page, "This memory was changed elsewhere");
    assert((await inTheEditor()) === typed && (await status(page)).includes("What you typed is still in the editor."), `${await inTheEditor()} / ${await status(page)}`);
    await assertPlain(page, "a memory that was changed elsewhere");
  },

  "a first list that comes late does not take the place of a newer one": async ({ page }) => {
    const late = [];
    let kept = SOME.slice(0, 1);
    let asked = 0;
    await openWith(page, []);
    await openTab(page, "Search");
    await reloadPage(page);
    await answerInstead(page, {
      "/api/memories": async () => {
        const answer = json({ memories: kept, unavailable: null });
        asked += 1;
        if (asked === 1) await new Promise((resolve) => late.push(resolve));
        return answer;
      },
      "/api/memory/save": async () => {
        kept = SOME.slice(0, 2);
        return json({ id: "m2", outcome: "saved" });
      },
    });
    await openTab(page, "Memories");
    await waitForText(page, "Loading…");
    await openTab(page, "Search");
    await openTab(page, "Memories");
    await page.waitForSelector("[data-memory=m1]");
    await clickButton(page, "New memory");
    await page.type(TEXT, "The crane was built in 1931.");
    await clickButton(page, "Save");
    await waitForText(page, "The memory is saved");
    const answered = page.waitForResponse((r) => r.url().endsWith("/api/memories"));
    late[0]();
    await answered;
    await new Promise((resolve) => setTimeout(resolve, 200));
    assert((await rows(page)).length === 2 && (await status(page)).includes("The memory is saved"), `${await rows(page)} / ${await status(page)}`);
  },

  "what came of a save is in the window, however far down the page you are": async ({ page }) => {
    for (const width of [1400, 390]) {
      await page.setViewport({ width, height: 780 });
      const row = many[13];
      await openWith(page, many, { "/api/memory/save": async () => json({ outcome: "duplicate", id: row.id }) });
      await openMemory(page, row.id);
      await page.waitForSelector(TEXT);
      await page.type(TEXT, " And more.");
      await pressWithTheKeyboard(page, "Save");
      await waitForText(page, "Nothing was saved");
      const { top, bottom, high, isOnTop } = await page.$eval(".memory-news > .base-notice", (el) => {
        const { top, bottom, left } = el.getBoundingClientRect();
        return { top, bottom, high: innerHeight, isOnTop: el.contains(document.elementFromPoint(left + 20, top + 20)) };
      });
      assert(top >= 0 && bottom <= high && isOnTop, `${width} px: the message stands from ${top} to ${bottom} in a window of ${high} px, on top: ${isOnTop}`);
    }
  },

  "a memory that starts with a long web address stays inside its question and its message": async ({ page }) => {
    const long = memory("m1", "fact", "https://docs.example.com/runbooks/payments/incident-response-checklist says to page twice");
    for (const width of [320, 390, 1400]) {
      await page.setViewport({ width, height: 800 });
      await openWith(page, [long, SOME[1]], { "/api/memory/delete": async () => json({ id: "m1", title: long.text }) });
      await askToDelete(page, "m1");
      const spills = () => page.$$eval("main .tab:not([hidden]) .base-notice", (all) => all.some((el) => el.scrollWidth > el.clientWidth || el.getBoundingClientRect().right > innerWidth) || document.documentElement.scrollWidth > innerWidth);
      assert(!(await spills()), `${width} px: the question is wider than its place`);
      await pressWithTheKeyboard(page, "Delete it", ".confirm");
      await waitForText(page, "is deleted");
      assert(!(await spills()), `${width} px: the message is wider than its place`);
      const gap = await page.$eval(".memories > [role=status] .base-notice", (el) => el.querySelector(".notice-close").getBoundingClientRect().top - el.querySelector("b").getBoundingClientRect().bottom);
      assert(gap >= 0, `${width} px: the button to close stands beside the title`);
    }
  },

  "what came of one memory does not go along to another one, and its title is in the window": async ({ page }) => {
    await page.setViewport({ width: 390, height: 667 });
    let kept = many;
    await openWith(page, many, {
      "/api/memories": async () => json({ memories: kept, unavailable: null }),
      "/api/memory/save": async () => json({ id: "n0", outcome: "saved" }),
      "/api/memory/delete": async () => json({ id: "n0", title: many[0].title }),
    });
    const assertFreshEditor = async (step) => {
      const { news, at, top, bottom } = await page.evaluate(() => {
        const { top, bottom } = document.querySelector("#memory-editor-title").getBoundingClientRect();
        return { news: document.querySelector(".memory-news").innerText, at: window.scrollY, top, bottom };
      });
      assert(news === "" && at === 0 && top >= 0 && bottom <= 667, `${step}: “${news}”, scrolled to ${at}, the title from ${top} to ${bottom}`);
    };
    const saveTheFirst = async () => {
      await openMemory(page, "n0");
      await pressWithTheKeyboard(page, "Save");
      await waitForText(page, "The memory is saved");
      await clickButton(page, "Back to the list");
      assert((await status(page)).includes("The memory is saved"), "above the list it is still said");
    };
    await saveTheFirst();
    await openMemory(page, "n1");
    await assertFreshEditor("another memory after a save");
    await clickButton(page, "Back to the list");
    await saveTheFirst();
    await clickButton(page, "New memory");
    await assertFreshEditor("a new memory after a save");
    await clickButton(page, "Back to the list");
    await askToDelete(page, "n0");
    kept = many.slice(1);
    await pressWithTheKeyboard(page, "Delete it", ".confirm");
    await waitForText(page, " is deleted");
    await openMemory(page, "n1");
    await assertFreshEditor("another memory after a delete");
  },

  "that a memory was changed elsewhere is said only while you change it": async ({ page }) => {
    let kept = SOME;
    await openWith(page, SOME, { "/api/memories": async () => json({ memories: kept, unavailable: null }) });
    const changeElsewhere = async (words) => {
      await openMemory(page, "m1");
      await page.type(TEXT, " Always.");
      await openTab(page, "Search");
      kept = [memory("m1", "lesson", words), ...SOME.slice(1)];
      await openTab(page, "Memories");
      await waitForText(page, "This memory was changed elsewhere");
    };
    await changeElsewhere("Ask the pilot twice.");
    await openMemory(page, "m2");
    await clickButton(page, "Discard");
    assert((await page.$eval(TEXT, (el) => el.value)) === SOME[1].text && (await status(page)) === "", `in another memory: ${await status(page)}`);
    await changeElsewhere("Ask the pilot three times.");
    await clickButton(page, "Close");
    await clickButton(page, "Discard");
    assert((await page.$(EDITOR)) === null && (await status(page)) === "", `above the list: ${await status(page)}`);
  },

  "a list that could not be read again is said until it is read": async ({ page }) => {
    let isLocked = false;
    await openWith(page, SOME, {
      "/api/memories": async () => (isLocked ? json({ error: "the store is locked" }, 503) : json({ memories: SOME, unavailable: null })),
      "/api/memory/save": async () => ((isLocked = true), json({ id: "m1", outcome: "saved" })),
    });
    await openMemory(page, "m1");
    await pressWithTheKeyboard(page, "Save");
    await waitForText(page, "The list could not be read again");
    await openMemory(page, "m2");
    assert((await status(page)).startsWith("The list can be out of date") && !(await status(page)).includes("is saved"), await status(page));
    await page.$eval(".memory-number", (el) => el.select());
    await page.type(".memory-number", "999");
    await clickButton(page, "Save");
    await waitForText(page, "Confidence must be a whole number from 0 to 100.");
    assert((await status(page)).startsWith("The list can be out of date"), `after a refusal: ${await status(page)}`);
    await clickButton(page, "Close");
    await clickButton(page, "Discard");
    assert((await status(page)).startsWith("The list can be out of date"), `above the list: ${await status(page)}`);
    isLocked = false;
    await pressWithTheKeyboard(page, "Read the list again", ".memories");
    await page.waitForFunction(() => document.querySelector(".memories > [role=status]").innerText === "", { timeout: 5_000 });
    assert((await focused(page)) === "New memory", `the keyboard stays on the page: ${await focused(page)}`);

    await openMemory(page, "m1");
    await pressWithTheKeyboard(page, "Save");
    await waitForText(page, "The list could not be read again");
    isLocked = false;
    await openTab(page, "Search");
    await openTab(page, "Memories");
    await page.waitForFunction(() => !document.querySelector(".memory-news").innerText.includes("could not be read again"), { timeout: 5_000 });
    await pressWithTheKeyboard(page, "Close this message");
    assert((await status(page)) === "" && (await focused(page)) === "Save", `after the message is closed: ${await focused(page)}`);
  },

  "on a low window the next memory opens at its title": async ({ page }) => {
    await page.setViewport({ width: 1400, height: 600 });
    await openWith(page, many, { "/api/memory/save": async () => json({ id: "n1", outcome: "saved" }) });
    await openMemory(page, "n1");
    await pressWithTheKeyboard(page, "Save");
    await waitForText(page, "The memory is saved");
    assert((await page.$eval(EDITOR, (el) => el.scrollTop)) > 0, "the editor is scrolled to the message");
    await page.focus("[data-memory=n4]");
    await page.keyboard.press("Enter");
    const { top, start } = await page.evaluate((s) => ({ top: document.querySelector("#memory-editor-title").getBoundingClientRect().top, start: document.querySelector(s).getBoundingClientRect().top }), EDITOR);
    assert(top >= start, `the title stands at ${top}, the editor starts at ${start}`);
  },

  "that a memory is deleted comes into the window once, and never covers the list": async ({ page }) => {
    for (const [width, height] of [[1400, 780], [390, 667]]) {
      await page.setViewport({ width, height });
      let kept = many;
      await openWith(page, many, {
        "/api/memories": async () => json({ memories: kept, unavailable: null }),
        "/api/memory/delete": async () => ((kept = many.filter((m) => m.id !== "n30")), json({ id: "n30", title: many[30].title })),
      });
      await page.$eval("[data-memory=n30]", (el) => el.scrollIntoView({ block: "center" }));
      await askToDelete(page, "n30");
      await pressWithTheKeyboard(page, "Delete it", ".confirm");
      await waitForText(page, " is deleted");
      const place = await page.$eval(".memories > [role=status] > .base-notice", (el) => {
        const { top, bottom, left } = el.getBoundingClientRect();
        return { top, bottom, isOnTop: el.contains(document.elementFromPoint(left + 20, top + 20)) };
      });
      assert(place.top >= 0 && place.bottom <= height && place.isOnTop, `${width} px: ${JSON.stringify(place)}`);
      await page.focus("[data-memory=n39]");
      const hidden = [];
      for (let i = 0; i < 12; i += 1) {
        await page.keyboard.down("Shift");
        await page.keyboard.press("Tab");
        await page.keyboard.up("Shift");
        hidden.push(...(await page.evaluate(() => {
          const el = document.activeElement;
          const { left, top, width, height } = el.getBoundingClientRect();
          return el.contains(document.elementFromPoint(left + width / 2, top + height / 2)) ? [] : [el.innerText];
        })));
      }
      assert(hidden.length === 0, `${width} px: covered while they have the focus: ${hidden.join("; ")}`);
    }
  },

  "a slow save or delete does not move the page that you read meanwhile": async ({ page }) => {
    const [saving, deleting] = [heldBack({ id: "m2", outcome: "saved" }), heldBack({ id: "m1", title: SOME[0].title })];
    await openWith(page, SOME, { "/api/memory/save": saving.answer, "/api/memory/delete": deleting.answer });
    await page.setViewport({ width: 1400, height: 500 });
    const readHealthUntil = async (work, words) => {
      await openTab(page, "Health");
      await waitForText(page, "What is indexed");
      await page.waitForNetworkIdle({ concurrency: 1, idleTime: 300 });
      const before = await page.evaluate(() => (window.scrollTo(0, 300), window.scrollY));
      const answered = page.waitForResponse((response) => response.url().endsWith("/api/memories"));
      work.letGo();
      await answered;
      await page.waitForFunction((w) => document.querySelector(".memories").textContent.includes(w), { timeout: 5_000 }, words);
      const after = await page.evaluate(() => window.scrollY);
      assert(before === 300 && after === before, `the page stands where it was, at ${before}: ${after}`);
      await openTab(page, "Memories");
    };
    await clickButton(page, "New memory");
    await page.type(TEXT, HORN);
    await clickButton(page, "Save");
    await waitForText(page, `Saving “${HORN}”. This can take a minute when Ollama is busy.`);
    await readHealthUntil(saving, "The memory is saved");
    await askToDelete(page, "m1");
    await clickButton(page, "Delete it");
    await waitForText(page, "Deleting “");
    await readHealthUntil(deleting, " is deleted");
  },
};
