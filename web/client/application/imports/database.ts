import { createImportDatabaseApi } from '@puppyone/cloud-core';
import { webCloudTransport } from '@/client/cloud_access/shared';
export type {
  ImportDatabaseSource, ImportDatabaseSourceCreate, ImportDatabaseSourceCreated,
  ImportDatabaseKeyType, ImportDatabaseTable, ImportDatabasePreview, ImportDatabaseSave,
  ImportDatabaseSaved, ImportDatabaseErrorDetail,
} from '@puppyone/cloud-core';
export const {
  createImportDatabaseSource, listImportDatabaseSources, getImportDatabaseSource, deleteImportDatabaseSource,
  listImportDatabaseTables, previewImportDatabaseTable, saveImportDatabaseTable,
} = createImportDatabaseApi(webCloudTransport);
