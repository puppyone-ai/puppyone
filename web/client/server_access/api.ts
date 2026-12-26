import { requestsFor } from '../bindings/api';

export const { raw, stream } = requestsFor('server');
export { openRelay, ticketSocket, ticketDestination } from '../bindings/realtime';
