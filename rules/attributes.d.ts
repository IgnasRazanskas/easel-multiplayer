/** What stands for the ids and paths in a scene or prefab file. */
export interface Named {
  entity(id: string): unknown;
  asset(path: string): unknown;
}

export function fieldsOf(
  fields: readonly object[],
  data: object,
  named: Named,
): Record<string, unknown>;
