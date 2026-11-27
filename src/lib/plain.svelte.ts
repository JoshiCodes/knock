/** Plain copy of reactive state, for sending over IPC. */
export function plain<T>(value: T): T {
	return $state.snapshot(value as unknown) as unknown as T;
}
