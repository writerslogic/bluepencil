import { appendFileSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { Manuscript, dismissalAddition, listFiles } from "../engine/bluepencil_web";

const FILE_NAME = "bluepencil.toml";

function isFile(path: string): boolean {
    try {
        return statSync(path).isFile();
    } catch {
        return false;
    }
}

/** The `bluepencil.toml` nearest to a document, as the CLI and the language server find it. */
export class Project {
    /** What to watch: the configuration and the word lists it names, including missing ones. */
    files: string[] = [];
    private applied = JSON.stringify([""]);

    /** `file` is the document's path, or nothing for one that is not on disk. */
    constructor(private readonly file: string | undefined) {}

    private locate(): string | undefined {
        if (!this.file) return undefined;
        for (let dir = dirname(this.file); ; dir = dirname(dir)) {
            const path = join(dir, FILE_NAME);
            if (isFile(path)) return path;
            if (dir === dirname(dir)) return undefined;
        }
    }

    /** Reads the configuration again and returns whether it changed. A broken one throws and changes nothing. */
    configure(manuscript: Manuscript): boolean {
        const path = this.locate();
        this.files = path ? [path] : [];
        try {
            const text = path ? readFileSync(path, "utf8") : "";
            const names = listFiles(text);
            const paths = names.map(name => resolve(dirname(path ?? ""), name));
            this.files.push(...paths);
            const lists = new Map(names.map((name, i) => [name, readFileSync(paths[i], "utf8")]));
            const state = JSON.stringify([text, ...lists]);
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
        const path = this.locate() ?? join(root, FILE_NAME);
        const text = isFile(path) ? readFileSync(path, "utf8") : "";
        appendFileSync(path, dismissalAddition(text, passage, rule));
    }
}
