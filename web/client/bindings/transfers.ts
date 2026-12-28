import { execute, type Operation } from './operations';
import { sendTransfer, putPart, type TransferOptions } from '../browser/transfers';

type Transfer = Exclude<Extract<Operation, [`uploads.${string}` | `etl.${string}`, ...string[]]>, ['uploads.part']>;

export function transfer<T>(
  operation: Transfer, options: TransferOptions = {}, query = '',
) {
  return execute(operation, query, (plan, login) => {
    if (plan.transport !== 'bff' || plan.access !== 'cloud') throw new Error('invalid_transport');
    const ignoreBody = operation[0] === 'uploads.cancel' || operation[0] === 'etl.remove';
    return sendTransfer<T>(plan, login, options, ignoreBody);
  });
}

export function uploadPart(
  task: string, number: number, blob: Blob, signal: AbortSignal, progress: (bytes: number) => void,
) {
  const query = new URLSearchParams({ task_id: task, part_number: String(number) });
  return execute(['uploads.part'], query.toString(), (plan, login) => {
    if (plan.transport !== 'bff' || plan.method !== 'PUT') throw new Error('invalid_transport');
    return putPart(plan, { blob, signal, progress }, login);
  });
}
