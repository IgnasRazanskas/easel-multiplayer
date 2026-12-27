// Written by Easel, for code editors. “Update Types” in the Package Manager writes it again.

/**
 * What a package can do in the Easel editor. A package extends the editor with a module in its
 * `editor/` folder that exports `activate`:
 *
 * ```js
 * // editor/index.js
 * // @ts-check
 * /** @param {import('./easel').Easel} easel *\/
 * export function activate(easel) {
 *   easel.commands.add({ id: 'hello', title: 'Say Hello', run: () => easel.notify('Hello!') });
 * }
 * ```
 *
 * Everything a package adds goes away by itself when the package is removed, turned off or changed.
 * The guide with examples is docs/editor-packages.md of Easel.
 */

import type { AppBase, CameraComponent, Entity } from 'playcanvas';

/** Called when the package starts. What it returns is called when it stops. */
export type Activate = (easel: Easel) => void | Cleanup | Promise<void | Cleanup>;

export type Cleanup = () => void;

export type Vec3 = [x: number, y: number, z: number];

/** `'#ff8000'`, or red, green and blue from 0 to 1. */
export type Color = string | readonly number[];

/** Something a package added. It can take it away again itself. */
export interface Added {
  remove(): void;
}

export interface Easel {
  /**
   * The version of this API. It goes up when something is added, and nothing is taken away. It is 1
   * for a package without `easel.api` in its `package.json`.
   */
  readonly apiVersion: number;
  readonly package: PackageAbout;
  readonly packages: Packages;
  readonly views: Views;
  readonly sceneView: SceneView;
  readonly scene: SceneAccess;
  readonly inspector: InspectorAccess;
  readonly commands: Commands;
  readonly assets: Assets;
  readonly files: Files;
  readonly programs: Programs;
  readonly consoles: Consoles;
  readonly play: Play;
  readonly build: Build;
  readonly ai: Ai;
  readonly ui: Ui;
  readonly storage: Storage;
  /** Shows a message in the corner of the window for a few seconds. */
  notify(message: string): void;
  /** Says something in a dialog. Resolves once the user closed it. */
  alert(message: string, options?: { detail?: string }): Promise<void>;
  /** Asks a question in a dialog. Resolves to true if the user agrees. */
  confirm(question: string, options?: { detail?: string; accept?: string }): Promise<boolean>;
  /** Calls back when the package stops, for what it did outside of this API. */
  onStop(cleanup: Cleanup): void;
}

export interface PackageAbout {
  /** The name that code imports the package by, such as `map-prototyper`. */
  readonly name: string;
  readonly title: string;
  /** From `package.json`. Empty without one. */
  readonly version: string;
  /** The address of a file in the package, for images, `fetch` and so on. */
  url(path: string): string;
  /** Where a file of the package is on this computer, for a program that reads or runs it. */
  file(path: string): string;
}

/**
 * The packages that the project links, this one included. A package that others build on finds out here
 * what they bring for it, so it does not have to know them.
 */
export interface Packages {
  /** Each comes after those that it needs. */
  linked(): LinkedPackage[];
  /**
   * Called when something in {@link linked} is different: a package was added, removed or updated, its
   * components changed, or the user allowed it something. Changes of its other files are not told.
   */
  onChange(listener: () => void): Added;
  /**
   * Every file in a folder of a package and in those in it, with paths relative to the package. None if
   * there is no such folder. It needs `"files"` in `easel.uses`, like {@link Files}.
   */
  list(name: string, folder?: string): Promise<{ readonly path: string; readonly size: number }[]>;
  /** Reads a file of a package. It needs `"files"` too. */
  readText(name: string, path: string): Promise<string>;
}

export interface LinkedPackage {
  readonly name: string;
  readonly title: string;
  /** From `package.json`. Empty without one. */
  readonly version: string;
  /** Where it is on this computer, with forward slashes. Null if it is not there. */
  readonly folder: string | null;
  /** The names of the packages that it needs, also of those that it works without. */
  readonly needs: readonly string[];
  /**
   * What of `easel.uses` in its `package.json` the user allowed. Look for `"programs"` before you
   * compile or run code of another package.
   */
  readonly can: readonly PackageUse[];
  /** What of it the user did not allow, or was not asked about yet. */
  readonly wants: readonly PackageUse[];
  /** The types of components that it adds, as in the files of its `components/` folder. */
  readonly components: readonly PackageComponent[];
}

export type PackageUse = 'programs' | 'files' | 'build' | 'ai';

export interface PackageComponent {
  /** As in saved scenes, such as `inventory:item`. */
  readonly type: string;
  readonly title: string;
  /** What scripts find it by: `entity.<property>`. */
  readonly property: string;
  /** Each has a `name`, a `type`, and what else its file says, such as `default`. */
  readonly fields: readonly ({ readonly name: string; readonly type: string } & Readonly<
    Record<string, unknown>
  >)[];
}

// --- Panels ---------------------------------------------------------------------------------------

/** The panels of Easel itself. */
export type PanelName =
  | 'hierarchy'
  | 'scene'
  | 'inspector'
  | 'project'
  | 'animGraph'
  | 'versionControl'
  | 'claude'
  | 'console';

export interface Views {
  /**
   * Adds a panel of its own. Users can move, resize and close it like every other panel, and get it
   * back with **Add Tab** in the menu of the tabs.
   */
  add(view: ViewOptions): View;
  /** Adds a strip to a panel of Easel, above or below what is in it. */
  extend(panel: PanelName, strip: StripOptions): Added;
  /**
   * The element of a panel of Easel, to change what is in it. What is inside can be different in
   * every version of Easel, so use the rest of this API where it can do the same.
   */
  element(panel: PanelName): HTMLElement;
  /** Makes sure that a panel of Easel can be seen. */
  show(panel: PanelName): void;
  /** Adds a style sheet to the window. An imported `.css` file does the same. */
  addStyle(css: string): Added;
}

export interface ViewOptions {
  /** Letters, digits, `-` and `_`. Easel remembers where the panel is by it. */
  id: string;
  title: string;
  /** Fills the empty panel. What it returns is called when the panel is taken away. */
  mount(element: HTMLElement): void | Cleanup;
  /** Whether it opens by itself the first time. Later it is as the user left it. True by default. */
  open?: boolean;
  /** The panel that it opens next to, as a tab. `'inspector'` by default. */
  beside?: PanelName;
}

export interface View extends Added {
  /** Opens the panel, or brings it to the front. */
  show(): void;
  readonly isShown: boolean;
}

export interface StripOptions {
  place?: 'top' | 'bottom';
  mount(element: HTMLElement): void | Cleanup;
}

// --- Scene view -----------------------------------------------------------------------------------

export interface SceneView {
  /**
   * Adds a section to the sidebar of the Scene view, which has a tab for each package along the
   * right edge. A click on the tab, or `N`, shows its sections, and a click on a title folds one.
   */
  addSection(section: SectionOptions): Section;
  /** Adds a button to the tools at the left of the Scene view, which starts and stops the tool. */
  addTool(tool: ToolOptions): Tool;
  /** Draws in the Scene view, whatever tool is active. Called for every frame. */
  addDrawing(draw: (draw: Draw) => void): Added;
  /** What is at a point of the Scene view, in pixels from its top left corner. */
  hit(x: number, y: number, options?: HitOptions): Hit | null;
  /** Where a point of the world is in the Scene view. Null if it is behind the camera. */
  toScreen(point: Readonly<Vec3>): { x: number; y: number } | null;
  /** Moves the camera so that these objects fill the view. */
  frame(ids: readonly string[]): void;
  /** Lies over the Scene view, for elements of your own. Only elements in it take the pointer. */
  readonly element: HTMLElement;
  /** For entities of your own: help lines, previews. They are never saved, selected or in a game. */
  readonly overlay: Entity;
  /** The entity that shows an object. Easel can replace it at any time, so do not keep it. */
  entityOf(id: string): Entity | null;
  /** The PlayCanvas application that draws the Scene view. */
  readonly app: AppBase;
  readonly camera: CameraComponent;
}

export interface SectionOptions {
  id: string;
  title: string;
  /**
   * The title of its tab, best one or two words. Sections with the same tab are together, also those
   * of other packages. The title of the package by default.
   */
  tab?: string;
  mount(element: HTMLElement): void | Cleanup;
  /** Whether it is unfolded the first time. True by default. */
  open?: boolean;
}

export interface Section extends Added {
  /** Opens the tab of this section and unfolds it. */
  show(): void;
}

export interface ToolOptions {
  id: string;
  title: string;
  icon?: Icon;
  /** How to use it, shown at the bottom of the Scene view while the tool is active. */
  hint?: string;
  /** Such as `'B'` or `'Shift+B'`. Starts and stops the tool. */
  shortcut?: string;
  /** The CSS cursor while the tool is active. `'crosshair'` by default. */
  cursor?: string;
  activate?(): void;
  /** The user chose another tool or pressed Escape, or the package stops. */
  deactivate?(): void;
  /** The left button was pressed. Moves and the release follow, also outside of the view. */
  pointerDown?(pointer: ToolPointer): void;
  /** The mouse moved over the view. `pointer.isDown` tells whether the left button is held. */
  pointerMove?(pointer: ToolPointer): void;
  pointerUp?(pointer: ToolPointer): void;
  /** What was started with `pointerDown` has to be undone: Escape was pressed while dragging. */
  cancel?(): void;
  /** A key was pressed while the tool is active. Return true to keep it from Easel. */
  keyDown?(event: KeyboardEvent): boolean | void;
  /**
   * The mouse wheel was turned over the view, or anywhere while the left button is held. Return true
   * to keep it from Easel, which changes the speed of flying with it.
   * @param steps 1 for each notch up and -1 for each down. Touchpads give parts of a step.
   */
  wheel?(steps: number, pointer: ToolPointer): boolean | void;
  /** Draws in the Scene view while the tool is active. Called for every frame. */
  draw?(draw: Draw): void;
}

export interface Tool extends Added {
  readonly isActive: boolean;
  activate(): void;
  deactivate(): void;
}

/** The mouse over the Scene view. */
export interface ToolPointer {
  /** In pixels from the top left corner of the view. */
  readonly x: number;
  readonly y: number;
  /** Whether the left button is held. */
  readonly isDown: boolean;
  readonly shift: boolean;
  /** Ctrl, or Cmd on macOS. */
  readonly ctrl: boolean;
  /** From the camera through the mouse. The direction has a length of 1. */
  readonly ray: { readonly origin: Vec3; readonly direction: Vec3 };
  /** The nearest face of an object under the mouse. */
  hit(options?: HitOptions): Hit | null;
  /** Where the mouse is on a plane through `point`. Null if it does not point there. */
  onPlane(point: Readonly<Vec3>, normal: Readonly<Vec3>): Vec3 | null;
  /** Where the mouse is on the ground: the plane at a height, 0 by default. */
  onGround(height?: number): Vec3 | null;
}

export interface HitOptions {
  /** Only looks at the objects for which this returns true. */
  filter?(id: string): boolean;
}

export interface Hit {
  /** The id of the object. */
  readonly id: string;
  readonly point: Vec3;
  /** Points away from the face, with a length of 1. */
  readonly normal: Vec3;
  /** From the camera. */
  readonly distance: number;
}

/** Draws for one frame, in world space and over the scene. */
export interface Draw {
  line(from: Readonly<Vec3>, to: Readonly<Vec3>, color?: Color): void;
  /** Lines from each point to the next, and from the last one to the first if `closed`. */
  path(points: readonly Readonly<Vec3>[], color?: Color, closed?: boolean): void;
  /** The edges of a box between two corners. */
  box(min: Readonly<Vec3>, max: Readonly<Vec3>, color?: Color): void;
  /** Text next to a point of the world. */
  label(point: Readonly<Vec3>, text: string): void;
}

// --- The scene ------------------------------------------------------------------------------------

/** A component as it is in a scene file, such as `{ type: 'mesh-renderer', mesh: 'builtin:cube' }`. */
export type ComponentData = { type: string } & Record<string, unknown>;

/** A copy of an object. Changing it changes nothing in the scene; `update` does. */
export interface SceneObject {
  readonly id: string;
  readonly name: string;
  readonly parent: string | null;
  /** The ids of the objects in it. */
  readonly children: readonly string[];
  readonly enabled: boolean;
  readonly tags: readonly string[];
  /**
   * True if it never moves, because it or an object that it is in is Static. Older Easels do not have
   * this, and refuse it in `create` and `update`: check with `'static' in object`.
   */
  readonly static: boolean;
  /** Relative to the parent, like `rotation` and `scale`. */
  readonly position: Vec3;
  /** Euler angles in degrees. */
  readonly rotation: Vec3;
  readonly scale: Vec3;
  /** All but the Transform. */
  readonly components: readonly ComponentData[];
}

/** What an object can have. Everything that is left out gets its default, or stays as it is. */
export interface ObjectFields {
  name?: string;
  enabled?: boolean;
  tags?: string[];
  /** That it never moves, with everything in it, so that the game can draw it faster. */
  static?: boolean;
  position?: Vec3;
  rotation?: Vec3;
  scale?: Vec3;
  components?: ComponentData[];
}

export interface NewObject extends ObjectFields {
  /** Lets components of the objects that are created with it name this one, instead of its id. */
  key?: string;
  /** The path of a prefab below `public/`, to add an instance of it. */
  prefab?: string;
  children?: NewObject[];
}

export interface ObjectChange extends ObjectFields {
  id: string;
  /** The types of components to take off. */
  removeComponents?: string[];
}

/**
 * The open scene, or the prefab that is open in prefab mode. Changes can be undone: each call is one
 * step, and all calls inside `step` are one together.
 */
export interface SceneAccess {
  /**
   * The file that is open, below `public/`, such as `scenes/Main.scene.json`, or that of the prefab in
   * prefab mode. Null for a scene that was not saved yet or is outside of `public/`. It is another one
   * after `opened`, and also when the file is moved or the scene is saved under another name.
   */
  readonly path: string | null;
  /** All objects, parents before their children. */
  objects(): SceneObject[];
  get(id: string): SceneObject | null;
  /** The ids of the selected objects. The last one was selected last. */
  readonly selection: readonly string[];
  select(ids: readonly string[]): void;
  /** Adds objects. Throws an error that says what is wrong with them. @returns The new ids. */
  create(objects: readonly NewObject[], parent?: string | null): string[];
  /** Changes objects. Only the fields that are given change. */
  update(changes: readonly ObjectChange[]): void;
  /** Deletes objects with everything in them. */
  delete(ids: readonly string[]): void;
  /**
   * Runs changes as one undo step. If it throws, all of them are taken back. It cannot wait for
   * something; `beginStep` is for that.
   */
  step<T>(label: string, change: () => T): T;
  /**
   * Starts an undo step that takes a while, such as a drag. Changes until `end` are part of it, and
   * `cancel` takes them back.
   */
  beginStep(label: string): { end(): void; cancel(): void };
  /** A point in the space of an object, in the world. */
  toWorld(id: string, point: Readonly<Vec3>): Vec3;
  /** A point of the world, in the space of an object. */
  toLocal(id: string, point: Readonly<Vec3>): Vec3;
  /**
   * Calls back after something happened:
   * - `changed`: objects were changed, added or deleted, also by undo
   * - `selected`: other objects were selected
   * - `opened`: another scene or prefab is shown, so ids from before are gone
   */
  on(event: 'changed' | 'selected' | 'opened', listener: () => void): Added;
}

export interface InspectorAccess {
  /** Adds a section below the components of the selected objects. */
  addSection(section: InspectorSectionOptions): Added;
}

export interface InspectorSectionOptions {
  id: string;
  title: string;
  /** Whether to show it for these objects. Always by default. */
  when?(objects: readonly SceneObject[]): boolean;
  /** Fills the section. It is called again each time the Inspector shows something else. */
  mount(element: HTMLElement, objects: readonly SceneObject[]): void | Cleanup;
}

// --- Commands -------------------------------------------------------------------------------------

export interface Commands {
  /** Adds a command to a menu, and to Find Action. What it returns can change it later. */
  add(command: CommandOptions): Command;
}

/** A command that was added. Everything here can be set at any time, and shows right away. */
export interface Command extends Added {
  title: string;
  tip: string;
  /**
   * For a command that switches something: whether it is on. Its button in the toolbar shows that, and a
   * check mark in the menu of Play.
   */
  isActive: boolean;
  /** Whether it does something that takes a while, which its button in the toolbar shows. */
  isBusy: boolean;
  /** Whether it is left out of menus and the toolbar, while there is nothing to use it for. */
  isHidden: boolean;
}

export interface CommandOptions {
  id: string;
  title: string;
  /** Such as `'Ctrl+Alt+B'`. Ctrl is Cmd on macOS. Shortcuts of Easel itself go first. */
  shortcut?: string;
  /**
   * Where it is: in the **Packages** menu of the window, which is the default, in its **File** menu, or
   * in the **+** menu of the Hierarchy for what adds objects to the scene. `'play'` is the menu of the
   * arrow beside Play, for settings of it, and needs `apiVersion` 7. `'none'` is for a button in the
   * toolbar that needs no menu.
   */
  menu?: 'packages' | 'file' | 'create' | 'play' | 'none';
  /** Also adds it to the menu of a right-click on objects, in the Scene view and the Hierarchy. */
  forObjects?: boolean;
  /** Also adds a button with the icon to the toolbar, beside Play. Those of one package are joined. */
  toolbar?: boolean;
  /** More about it, shown while the mouse is over its button in the toolbar. */
  tip?: string;
  /** For the **+** menu and the toolbar. `gameObject` by default. */
  icon?: Icon;
  /** Whether it can be used now. Always by default. */
  enabled?(): boolean;
  run(target: CommandTarget): void | Promise<void>;
}

export interface CommandTarget {
  /**
   * The id of the object that a new one goes into, if the user right-clicked one and chose the command
   * among what adds objects. Null everywhere else.
   */
  readonly parent: string | null;
}

// --- Files ----------------------------------------------------------------------------------------

/** The files in `public/` of the project. Paths are relative to it, such as `maps/wall.mesh.glb`. */
export interface Assets {
  /** Every file, also those of linked packages. */
  list(): { readonly path: string; readonly size: number }[];
  read(path: string): Promise<Uint8Array>;
  readText(path: string): Promise<string>;
  /** Writes a file, and its folders. Undo does not take it back. */
  write(path: string, contents: string | Uint8Array): Promise<void>;
  /** Writes a mesh that a Mesh Renderer can use. The path ends with `.mesh.glb`. */
  writeMesh(path: string, mesh: MeshData): Promise<void>;
}

/** Triangles. Their front is the side from which the corners go counterclockwise. */
export interface MeshData {
  /** Three numbers for each vertex. */
  positions: ArrayLike<number>;
  /** Three for each triangle. */
  indices: ArrayLike<number>;
  /** Three numbers for each vertex. Without them, every face is flat. */
  normals?: ArrayLike<number>;
  /** Two numbers for each vertex. */
  uvs?: ArrayLike<number>;
  /**
   * The slot for a material of each triangle, counted from 0 without leaving one out. All are in one
   * slot by default.
   */
  slots?: ArrayLike<number>;
}

/**
 * Files of the project outside of `public/`, such as settings of a tool, or a template that a package
 * comes with. Paths are relative to the project. It needs `"files"` in `easel.uses` of the
 * `package.json`, which the user has to allow.
 */
export interface Files {
  /**
   * Every file in a folder and in those in it, without `node_modules`. The project by default.
   * @param options.deep False for only the files right in the folder.
   */
  list(
    folder?: string,
    options?: { deep?: boolean },
  ): Promise<{ readonly path: string; readonly size: number }[]>;
  read(path: string): Promise<Uint8Array>;
  readText(path: string): Promise<string>;
  /** Writes a file, and its folders. Undo does not take it back. */
  write(path: string, contents: string | Uint8Array): Promise<void>;
  /** Moves a file or folder to the Recycle Bin or Trash. */
  remove(path: string): Promise<void>;
  /**
   * Called each time Easel has read the project again, as any file can be another one then: when the user
   * comes back to its window, and after Git, the AI or a package changed something. It does not tell
   * which files changed, if any, so look only at those that matter.
   */
  onChange(listener: () => void): Added;
  /**
   * Copies a folder of the package to the project. Files that someone made or changed stay as they are,
   * unless `replace` is true, so it can be called again to get those of a newer version of the package.
   * Links, `node_modules` and folders with a `CACHEDIR.TAG`, such as the `target` of Cargo, are left out.
   */
  install(options: InstallOptions): Promise<InstallResult>;
  /**
   * Makes one file of the scripts of the game that a program of the package runs without a page, such as a
   * server. Everything that they import is in it, also from npm and of PlayCanvas, but only what they use.
   */
  bundleScripts(options: ScriptBundleOptions): Promise<ScriptBundle>;
}

export interface ScriptBundleOptions {
  /**
   * A module of the package, such as `robot/start.js`. It exports `start(classes)`, which gets the classes
   * once their files ran. For the scripts, it is what they import from the package.
   */
  entry: string;
  /** The name of a class that the package exports. Only scripts that extend it are in the file. */
  extends: string;
  /**
   * Functions of these scripts that the program does not run. What is in them is left out, with the imports
   * that only they use. `'update'` is one name, `'*Changed'` many, and `'@shown'` those with that
   * tag of `easel.scriptTags` in their comment.
   */
  without?: readonly string[];
  /** `'play'` makes `import.meta.env.DEV` true, as in Play. `'build'` by default. */
  mode?: 'play' | 'build';
}

export interface ScriptBundle {
  /** A classic script for an engine that knows today's JavaScript. */
  readonly code: string;
  /** Its source map as JSON. The files are named from the project, and `ignoreList` has those of the package. */
  readonly map: string;
  /** Where Easel put it on this computer, with `.map` next to it, until the package asks again. */
  readonly file: string;
  /** The classes in it, with their files. */
  readonly scripts: readonly { readonly name: string; readonly path: string }[];
}

export interface InstallOptions {
  /** The folder in the package. */
  from: string;
  /** The name of the linked package that has the folder. This package by default. */
  package?: string;
  /** The folder in the project, which is made if needed. The project itself by default. */
  to?: string;
  /** Also replaces files that someone made or changed. Only for folders that nobody should change. */
  replace?: boolean;
}

/** Paths in the project. Files that were the same already are in none of the lists. */
export interface InstallResult {
  /** Those that were not there. */
  readonly added: readonly string[];
  /** Those that are newer now: nobody changed them, or `replace` was true. */
  readonly updated: readonly string[];
  /** Those that were left alone, because someone made or changed them. */
  readonly kept: readonly string[];
}

// --- Programs -------------------------------------------------------------------------------------

/**
 * Runs programs on the computer of the user. It needs `"programs"` in `easel.uses` of the
 * `package.json`, which the user has to allow.
 */
export interface Programs {
  /**
   * Where a program such as `cargo` is, on the PATH or where installers put it. Null if it is not on
   * this computer.
   */
  find(name: string): Promise<string | null>;
  /**
   * Runs a program to its end. Rejects if it cannot be started or was stopped with `signal`, but not
   * if it fails: `problem` tells that.
   */
  run(options: RunOptions): Promise<RunResult>;
  /**
   * Starts a program that goes on in the background, also when the code of the package or the window
   * starts again. It ends when the project or Easel is closed, or the package is removed or turned
   * off, with every program that it started itself.
   */
  start(options: StartOptions): Promise<Program>;
  /** A program that was started before, also if it has ended by now. */
  get(id: string): Promise<Program | null>;
  /**
   * Downloads files that are too large for the repository of the package, such as finished programs, and
   * keeps them for all projects. Only once: when they are there, it needs no internet.
   * @returns The folder that has all of them, on this computer. Rejects with a message for the user if one
   * cannot be downloaded, or is not exactly the file that was asked for.
   */
  download(options: DownloadOptions): Promise<string>;
}

export interface DownloadOptions {
  /** By the names that they get in the folder. */
  files: Readonly<Record<string, DownloadFile>>;
  signal?: AbortSignal;
  /** Called with how much is there, from 0 to 1. Never if nothing has to be downloaded. */
  onProgress?: (part: number) => void;
}

export interface DownloadFile {
  /**
   * An address with `https://` that always gives the same file, such as one of a release on GitHub. If it
   * ends in `.gz` and the name does not, Easel unpacks the file.
   */
  url: string;
  /** The SHA-256 checksum of the file, unpacked, as 64 characters in lower case. */
  sha256: string;
  /** Its size in bytes, unpacked. */
  size: number;
}

export interface ProgramOptions {
  /**
   * The name of a program on the PATH, or a path: absolute, or relative to the project with a slash in
   * it. Never a command line.
   */
  command: string;
  /** Each reaches the program as it is, also with spaces and quotes in it. */
  args?: readonly string[];
  /** The folder it runs in, relative to the project or absolute. The project by default. */
  folder?: string;
  /** Added to the environment. */
  env?: Readonly<Record<string, string>>;
  /** Called with what it prints, a few times a second at most. */
  onOutput?: (text: string, isError: boolean) => void;
}

export interface RunOptions extends ProgramOptions {
  /** What it can read from its input. Nothing by default. */
  input?: string;
  /** Stops it. */
  signal?: AbortSignal;
}

export interface RunResult {
  /** 0 if it succeeded, as programs have it. Null if something else ended it. */
  readonly exitCode: number | null;
  /** Why it did not succeed, such as `It ended with the code 1.` Null if it did. */
  readonly problem: string | null;
  /** What it printed, without what it printed as errors. */
  readonly output: string;
  readonly errors: string;
}

export interface StartOptions extends ProgramOptions {
  /** Letters, digits, `-` and `_`. Only one with this id can run at a time. */
  id: string;
}

export interface Program {
  readonly id: string;
  readonly isRunning: boolean;
  /** Null while it runs, and if it was stopped. */
  readonly exitCode: number | null;
  /** Why it ended by itself. Null while it runs, if it was stopped, and if it succeeded. */
  readonly problem: string | null;
  /** The last 50,000 characters that it printed. */
  readonly output: readonly { readonly text: string; readonly isError: boolean }[];
  /** Called with what it prints from now on. */
  onOutput(listener: (text: string, isError: boolean) => void): Added;
  /** Called when it ends, also if it is stopped. */
  onEnd(listener: () => void): Added;
  /** Writes to its input. */
  write(text: string): Promise<void>;
  /** Ends it, with all that it started. Resolves once it has ended. */
  stop(): Promise<void>;
}

// --- Consoles -------------------------------------------------------------------------------------

export interface Consoles {
  /**
   * Adds a panel with text, such as what a program prints. It does not open by itself: users get it with
   * **Add Tab**, or the package shows it.
   */
  add(options: ConsoleOptions): OutputConsole;
}

export interface ConsoleOptions {
  /** Letters, digits, `-` and `_`. It is a panel, so no view of the package can have the same. */
  id: string;
  title: string;
  /** Whether it is also beside the messages of the game in Play windows. False by default. */
  inPlay?: boolean;
  /** Shown while there is no text. */
  empty?: string;
}

/** Text and errors, of which the last 50,000 characters stay. */
export interface OutputConsole extends Added {
  /** Adds text as it is, also a part of a line. It can be passed on as `onOutput` of a program. */
  readonly write: (text: string, isError?: boolean) => void;
  /** Adds a line. */
  readonly print: (line: string, isError?: boolean) => void;
  clear(): void;
  /**
   * What is wrong now. It stays above the text, and in the Console of Easel, until it is null again.
   * Games that show this console print it as an error.
   */
  problem: string | null;
  /**
   * What goes on now, such as `running on port 7777`. Play windows show it beside the title, instead of
   * the problem.
   */
  status: string | null;
  /** Can change, like {@link ConsoleOptions.inPlay}. */
  inPlay: boolean;
  /** Can change, like {@link ConsoleOptions.empty}. */
  empty: string;
  /**
   * Shows what a program in the background printed and prints, and `program.problem` when it ends.
   * Only one at a time.
   */
  follow(program: Program): void;
  /** Opens the panel, or brings it to the front. */
  show(): void;
  readonly isShown: boolean;
}

// --- Play -----------------------------------------------------------------------------------------

/** Takes part when the user presses Play. */
export interface Play {
  /** Whether a Play window is open. */
  readonly isPlaying: boolean;
  /**
   * Called each time the user presses Play. The window opens at once, and its game starts when what
   * this returns has resolved, or right away if the user does not want to wait. It also starts after
   * an error, which it prints. Those of several packages run one after the other.
   */
  before(prepare: (start: PlayStart) => void | Promise<void>): Added;
  /** Called when a Play window opens while there is no other, also if its game still waits. */
  onStart(listener: () => void): Added;
  /** Called when the last Play window is closed. */
  onStop(listener: () => void): Added;
}

export interface PlayStart {
  /**
   * Aborted when nobody waits anymore: the user started the game without waiting, closed it, or pressed
   * Play again, which calls `prepare` again once this one is over.
   */
  readonly signal: AbortSignal;
  /** Shows in the window what it waits for, such as `Compiling…`. */
  readonly message: (text: string) => void;
}

// --- The AI Code panel ----------------------------------------------------------------------------

/**
 * Gives the AI of the **AI Code** panel tools, next to those of Easel. It needs `"ai"` in `easel.uses`
 * of the `package.json`, which the user has to allow.
 */
export interface Ai {
  /**
   * Adds a tool, which chats get from their next message on. What all tools of the package say about
   * themselves can have 4,000 characters together, as it is a part of every chat.
   */
  addTool(tool: AiTool): Added;
}

export interface AiTool {
  /** Lowercase letters, digits and `_`, such as `add_item`. The AI sees the package before it. */
  name: string;
  /** What the chat calls it for the user, such as `Add an item`. */
  title: string;
  /** Tells the AI what it does and when to use it. */
  description: string;
  /** What it is called with. Easel checks it before `run`. */
  input?: readonly AiToolInput[];
  /**
   * True for a tool that changes nothing. After others, Easel saves the open scene and prefab and
   * clears the undo history, as after its own tools.
   */
  readOnly?: boolean;
  /**
   * Does it. What it returns goes to the AI: a text, or anything else as JSON. The message of an error
   * does too, so it should say what to do instead. It has five minutes, and other tools wait for it.
   * @param options.signal Aborted when nobody waits for the result anymore.
   */
  run: (input: AiToolValues, options: { readonly signal: AbortSignal }) => unknown;
}

export interface AiToolInput {
  name: string;
  type: 'string' | 'number' | 'boolean';
  /** Tells the AI what it is. */
  description: string;
  /** True for a list of these. */
  array?: boolean;
  /** The only texts there are. */
  options?: readonly string[];
  min?: number;
  max?: number;
  /** True if it can be left out. It is not in the values then. */
  optional?: boolean;
}

/** By the names in `input`. Their types were checked, so use them as what they are. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type AiToolValues = Readonly<Record<string, any>>;

// --- Build Game -----------------------------------------------------------------------------------

/**
 * Takes part in **Build Game**. It needs `"build"` in `easel.uses` of the `package.json`, which the
 * user has to allow.
 */
export interface Build {
  /**
   * Adds a step, which gets a switch and its options in the dialog. Steps run in the order they were
   * added, one after the other. An error in one stops the build, and leaves the last build as it is.
   */
  addStep(step: BuildStep): Added;
}

export interface BuildStep {
  /** Letters, digits, `-` and `_`. Easel remembers the choices of the user by it. */
  id: string;
  title: string;
  /** What it does, below the title. */
  description?: string;
  /** Beside the title. A piece of a puzzle by default. */
  icon?: Icon;
  /**
   * The folder that `run` fills, relative to the project, such as `build/levels`. The user can choose
   * another one. Without it, what `run` makes becomes part of the game.
   */
  folder?: string;
  /**
   * Makes it a step of desktop apps only, which web builds leave out. What `run` makes goes into the app,
   * next to the game, so it cannot have a `folder`. `true` is for files only.
   */
  app?: boolean | AppProgram;
  /** Whether it is on until the user turns it off. True by default. */
  on?: boolean;
  options?: readonly BuildOption[];
  /**
   * Called before anything is built, for files that the game needs. Can return the names of files that
   * only the package knows of, or texts with them, so that they are not left out as unused.
   */
  prepare?: (start: BuildStart) => BuildNeeds | Promise<BuildNeeds>;
  /**
   * Returns names or texts like `prepare`, for files that the game needs also without this step. Called in
   * every build, after `prepare` if the step is on, so it must be quick and make nothing. An error in it is
   * only a warning while the step is off.
   */
  needs?: (start: BuildStart) => BuildNeeds | Promise<BuildNeeds>;
  /**
   * Called with the finished game, before it replaces the last build. A step with a `folder` can return a
   * few words about what it made, such as `For Windows and Linux`. The result and the history show them.
   */
  run?: (build: BuiltGame) => void | string | Promise<void | string>;
}

/**
 * A program that runs hidden while the game does, in the folder that the step made. It ends when its
 * standard input closes, which it has to look at. What it prints is in `log.txt` of the game.
 */
export interface AppProgram {
  /** A file that `run` makes, without `.exe`. */
  program: string;
  /**
   * `{port}` in them becomes a free port of the computer, which the game finds in
   * `globalThis.easelApp.programs['<package>/<id>'].port`. `{origin}` becomes the address of the game's page,
   * for a program that only answers pages that it knows.
   */
  args?: readonly string[];
}

export type BuildNeeds = void | string | readonly string[];

/** A choice for the user, which is written like a field of a component. */
export interface BuildOption {
  /** What it is called in `options` of the build. */
  name: string;
  type: 'boolean' | 'number' | 'string';
  /** Made of the name by default. */
  title?: string;
  /** Shown when the mouse is over it. */
  description?: string;
  /** `false`, `0`, an empty text or the first of `options` by default. */
  default?: boolean | number | string;
  /** The only values there are, for a text or number. */
  options?: readonly (string | number | { value: string | number; label: string })[];
  placeholder?: string;
  min?: number;
  max?: number;
  step?: number;
}

export interface BuildStart {
  /** Such as `1.4.0`. */
  readonly version: string;
  /** Whether files should be small rather than easy to read. */
  readonly minify: boolean;
  /** The scenes in the build, relative to `public`, such as `scenes/Main.scene.json`. */
  readonly scenes: readonly string[];
  readonly startScene: string | null;
  /** What the user chose, by the names of the options. */
  readonly options: Readonly<Record<string, boolean | number | string>>;
  /** The system that the game becomes a desktop app for. Null for a web build. */
  readonly system: 'windows' | null;
  /** Aborted when the user cancels the build. Nothing that the step does counts after that. */
  readonly signal: AbortSignal;
  /**
   * Shows what the step does.
   * @param part How much of it is done, from 0 to 1. Leave it out if nobody knows.
   */
  readonly progress: (message: string, part?: number) => void;
  /** Tells the user about something that did not work, though the build goes on. */
  readonly warn: (message: string) => void;
}

export interface BuiltGame extends BuildStart {
  readonly game: BuildFolder;
  /** An empty folder for what the step makes. */
  readonly output: BuildOutput;
}

/** A folder that is only there during the step. Paths in it have forward slashes. */
export interface BuildFolder {
  /** Where it is on this computer, for a program. */
  readonly path: string;
  readonly list: () => Promise<{ readonly path: string; readonly size: number }[]>;
  readonly read: (path: string) => Promise<Uint8Array>;
  readonly readText: (path: string) => Promise<string>;
}

export interface BuildOutput extends BuildFolder {
  readonly write: (path: string, contents: string | Uint8Array) => Promise<void>;
  /**
   * Copies a file or folder.
   * @param from Relative to the project, or absolute in the project, the package or the build.
   */
  readonly copy: (from: string, to: string) => Promise<void>;
}

// --- Controls -------------------------------------------------------------------------------------

/** The name of an icon of Easel, or the markup of one: 16 by 16, and with `currentColor`. */
export type Icon = IconName | `<svg${string}`;

export type IconName =
  | 'gameObject'
  | 'prefab'
  | 'file'
  | 'scene'
  | 'material'
  | 'mesh'
  | 'image'
  | 'ui'
  | 'move'
  | 'rotate'
  | 'scale'
  | 'folder'
  | 'camera'
  | 'light'
  | 'particles'
  | 'sound'
  | 'repeat'
  | 'stop'
  | 'pause'
  | 'lock'
  | 'back'
  | 'more'
  | 'server'
  | 'output';

/** An input with its label. */
export interface Control<T> {
  readonly element: HTMLElement;
  /** Setting it does not call `onChange`. */
  value: T;
  disabled: boolean;
}

export interface ControlOptions<T> {
  value: T;
  /** Shown while the mouse is over the label. */
  tip?: string;
  /** Called while the user types or drags. */
  onChange?(value: T): void;
}

export interface MenuItem {
  label?: string;
  /** A line instead of an entry. */
  separator?: boolean;
  disabled?: boolean;
  run?(): void;
  /** Entries of a menu inside the menu. */
  items?: MenuItem[];
}

/** Makes controls that look and work like those of Easel. Append their `element` to a view. */
export interface Ui {
  button(
    label: string,
    onClick: () => void | Promise<void>,
    options?: { icon?: Icon; tip?: string; primary?: boolean },
  ): HTMLButtonElement;
  number(
    label: string,
    options: ControlOptions<number> & {
      min?: number;
      max?: number;
      step?: number;
      /** Adds a slider. It needs `min` and `max`. */
      slider?: boolean;
    },
  ): Control<number>;
  text(label: string, options: ControlOptions<string> & { placeholder?: string }): Control<string>;
  checkbox(label: string, options: ControlOptions<boolean>): Control<boolean>;
  select(
    label: string,
    options: ControlOptions<string> & { items: readonly { value: string; label: string }[] },
  ): Control<string>;
  /** Red, green and blue from 0 to 1, and also the opacity if the value has four numbers. */
  color(label: string, options: ControlOptions<number[]>): Control<number[]>;
  /** Two to four numbers next to each other. */
  vector(label: string, options: ControlOptions<number[]>): Control<number[]>;
  /** A label with an element of your own behind it. */
  row(label: string, element: HTMLElement): HTMLElement;
  /** Buttons and such next to each other. */
  buttons(...elements: HTMLElement[]): HTMLElement;
  /** Elements below a title that folds them. */
  group(title: string, ...elements: HTMLElement[]): HTMLElement;
  /** Dimmed text. */
  note(text: string): HTMLElement;
  icon(icon: Icon): SVGElement;
  /** Opens a menu at a point of the window, such as `event.clientX` and `event.clientY`. */
  menu(x: number, y: number, items: readonly MenuItem[]): void;
}

/** Remembers values for this user and this project. They are not part of the project. */
export interface Storage {
  /** What was set before, or the fallback. */
  get<T>(key: string, fallback: T): T;
  /** @param value Anything that JSON can have. `undefined` forgets it. */
  set(key: string, value: unknown): void;
}
