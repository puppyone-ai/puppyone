export function unwrapMaybeEnvelope<T>(value: unknown): T {
  if (
    value &&
    typeof value === 'object' &&
    !Array.isArray(value) &&
    'code' in value &&
    'data' in value &&
    (value as { code?: unknown }).code === 0
  ) {
    return (value as { data: T }).data;
  }
  return value as T;
}
