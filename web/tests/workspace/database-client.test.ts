import { describe, expect, it } from 'vitest';
import { transport } from './cloudTransport';
import { createImportDatabaseApi, type ImportDatabaseSource } from '../../packages/cloud-core/src/endpoints/importDatabase';

const source: ImportDatabaseSource = { id: 'source/1', project_id: 'project/1', name: 'Database', provider: 'supabase', is_active: true, last_used_at: null, created_at: 'now' };
describe('Database Import source client', () => {
  it('keeps one-time source and save identities and preserves user table data', async () => {
    const t = transport(); const api = createImportDatabaseApi(t);
    const base = '/api/v1/imports/database/sources';
    const body = { name: 'Database', project_url: 'https://database.example.test', api_key: 'one-time-test-input' };
    t.post.mockResolvedValue({ source, database_info: {} });
    await api.createImportDatabaseSource('project/1', body);
    expect(t.post).toHaveBeenLastCalledWith(base + '?project_id=project%2F1', body);
    t.get.mockResolvedValue([source]);
    await api.listImportDatabaseSources('project/1');
    expect(t.get).toHaveBeenLastCalledWith(base + '?project_id=project%2F1');
    t.get.mockResolvedValue(source); await api.getImportDatabaseSource(source.id);
    expect(t.get).toHaveBeenLastCalledWith(base + '/source%2F1');
    t.get.mockResolvedValue([]); await api.listImportDatabaseTables(source.id);
    expect(t.get).toHaveBeenLastCalledWith(base + '/source%2F1/tables');
    const table = { columns: ['connection_id'], rows: [{ connection_id: 'user-value' }], row_count: 1, execution_time_ms: 1 };
    t.get.mockResolvedValue(table);
    expect(await api.previewImportDatabaseTable(source.id, 'a b&c', 7)).toEqual(table);
    expect(t.get).toHaveBeenLastCalledWith(base + '/source%2F1/tables/a%20b%26c/preview?limit=7');
    t.post.mockResolvedValue({ import_database_source_id: source.id, content_path: 'file.json', row_count: 1 });
    await api.saveImportDatabaseTable(source.id, 'project/1', { table: 'items', name: 'file' });
    expect(t.post).toHaveBeenLastCalledWith(base + '/source%2F1/save?project_id=project%2F1', { table: 'items', name: 'file' });
    await api.deleteImportDatabaseSource(source.id);
    expect(t.del).toHaveBeenLastCalledWith(base + '/source%2F1');
  });

  it('rejects wrong Project/source, duplicate rows, credentials and old envelopes', async () => {
    const t = transport(); const api = createImportDatabaseApi(t);
    for (const rows of [[{ ...source, project_id: 'foreign' }], [{ ...source, api_key: 'unexpected' }], [source, source]]) {
      t.get.mockResolvedValue(rows);
      await expect(api.listImportDatabaseSources('project/1')).rejects.toThrow();
    }
    t.get.mockResolvedValue({ ...source, id: 'other' });
    await expect(api.getImportDatabaseSource(source.id)).rejects.toThrow('identity');
    t.post.mockResolvedValue({ connection: source, database_info: {} });
    await expect(api.createImportDatabaseSource('project/1', { name: 'x', project_url: 'u', api_key: 'k' })).rejects.toThrow();
    t.post.mockResolvedValue({ import_database_source_id: 'another', content_path: 'file.json', row_count: 0 });
    await expect(api.saveImportDatabaseTable(source.id, 'project/1', { name: 'x', table: 'items' })).rejects.toThrow('another source');
  });

  it('never drops empty identity or falls back on errors', async () => {
    const t = transport(); const api = createImportDatabaseApi(t);
    await expect(api.listImportDatabaseSources('')).rejects.toThrow('explicit');
    await expect(api.deleteImportDatabaseSource('')).rejects.toThrow('explicit');
    expect(t.get).not.toHaveBeenCalled(); expect(t.del).not.toHaveBeenCalled();
    t.get.mockRejectedValue(new Error('403 forbidden'));
    await expect(api.getImportDatabaseSource(source.id)).rejects.toThrow('403');
    expect(t.get).toHaveBeenCalledTimes(1);
  });
});
