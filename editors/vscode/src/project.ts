import { appendFileSync, readFileSync, statSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { Manuscript, dismissalAddition, listFiles } from "../engine/bluepencil_web";

const FILE_NAME = "bluepencil.toml";

/** The `bluepencil.toml` nearest to a document, as the CLI and the language server find it. */
export class Project {
    /** What to watch: the configuration and the word lists it names, including missing ones. */
    files: string[] = [];
    private applied = JSON.stringify([undefined, ""]);

    /** `file` is the document's path, or nothing for one that is not on disk. */
    constructor(private readonly file: string | undefined) {}

    private locate(): string | undefined {
        if (!this.file) return undefined;
        for (let dir = dirname(this.file); ; dir = dirname(dir)) {
            const path = join(dir, FILE_NAME);
            if (statSync(path, { throwIfNoEntry: false })?.isFile()) return path;
            if (dir === dirname(dir)) return undefined;
        }
    }

    private read(path: string | undefined) {
        this.files = path ? [path] : [];
        const text = path ? readFileSync(path, "utf8") : "";
        const names = listFiles(text);
        const paths = names.map(name => resolve(dirname(path ?? ""), name));
        this.files.push(...paths);
        const lists = new Map(names.map((name, i) => [name, readFileSync(paths[i], "utf8")]));
        return { text, lists, state: JSON.stringify([path, text, ...lists]) };
    }

    /** Reads the configuration again and returns whether it changed. A broken one throws and changes nothing. */
    configure(manuscript: Manuscript): boolean {
        const path = this.locate();
        try {
            const { text, lists, state } = this.read(path);
            if (state === this.applied) return false;
            manuscript.configure(text, lists);
            this.applied = state;
            return true;
        } catch (error) {
            throw new Error(`${path}: ${error instanceof Error ? error.message : error}`);
        }
    }

    /** Records a dismissal in the configuration, or in a new one in `root`. */
    dismiss(passage: string, rule: string, root: string): void {
        if (!this.file || !isAbsolute(this.file) || !isAbsolute(root)) throw new Error("No file on disk.");
        const dir = relative(root, dirname(this.file));
        if (isAbsolute(dir) || dir === ".." || dir.startsWith(`..${sep}`)) throw new Error("Wrong workspace folder.");
        const path = this.locate();
        const { text, state } = this.read(path);
        if (state !== this.applied) throw new Error("The project changed. Refresh the findings first.");
        appendFileSync(path ?? join(root, FILE_NAME), dismissalAddition(text, passage, rule), { flag: path ? "a" : "wx" });
    }
}
