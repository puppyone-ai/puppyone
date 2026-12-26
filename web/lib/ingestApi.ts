/**
 * Ingest API Client (compatibility facade)
 *
 * Product entry points are split:
 * - File upload -> Upload service
 * - SaaS/URL snapshot -> Import service
 *
 * This module remains for legacy callers and task/ETL management APIs.
 *
 * Backend: /api/v1/upload/*, /api/v1/imports, and legacy /api/v1/ingest/*
 */

import { getAccessToken } from '@/client/browser/http';
import { json as sendJson } from '@/client/bindings/api';


// === Enums ===

export type SourceType = 'file' | 'saas' | 'url';

export type IngestType =
  | 'pdf'
  | 'image'
  | 'document'
  | 'text'
  | 'github'
  | 'notion'
  | 'gmail'
  | 'google_drive'
  | 'google_sheets'
  | 'google_docs'
  | 'google_calendar'
  | 'airtable'
  | 'linear'
  | 'web_page';

export type IngestStatus =
  | 'pending'
  | 'processing'
  | 'completed'
  | 'failed'
  | 'cancelled';

export type IngestMode = 'smart' | 'raw' | 'structured';

// === Request/Response Types ===

export interface IngestSubmitItem {
  task_id: string;
  source_type: SourceType;
  ingest_type: IngestType;
  status: IngestStatus;
  filename?: string;
  s3_key?: string;
  error?: string;
}

export interface IngestSubmitResponse {
  items: IngestSubmitItem[];
  total: number;
}

export interface IngestTaskResponse {
  task_id: string;
  source_type: SourceType;
  ingest_type: IngestType;
  status: IngestStatus;
  progress: number;
  message?: string;
  content_path?: string;
  items_count?: number;
  error?: string;
  created_at: string;
  updated_at: string;
  completed_at?: string;
  filename?: string;
}

export interface BatchTaskQuery {
  task_id: string;
  source_type: SourceType;
}

export interface BatchTaskResponse {
  tasks: IngestTaskResponse[];
  total: number;
}

export interface IngestHealthResponse {
  status: string;
  file_worker: {
    queue_size: number;
    task_count: number;
    worker_count: number;
  };
}

// === File Upload Params ===

export interface FileIngestParams {
  projectId: string;
  files: File[];
  mode?: IngestMode;
  ruleId?: number;
  path?: string;
  parentPath?: string;
  jsonPath?: string;
}

// === SaaS Import Params ===

export interface SaaSIngestParams {
  projectId: string;
  url: string;
  name?: string;
}

interface ImportJobCompatResponse {
  id: string;
  source_url: string;
  status: 'queued' | 'running' | 'completed' | 'failed' | 'cancelled';
  result_path?: string | null;
}

// === Utility Functions ===

/**
 * Check if status is terminal (completed, failed, or cancelled)
 */
export function isTerminalStatus(status: IngestStatus): boolean {
  return status === 'completed' || status === 'failed' || status === 'cancelled';
}

/**
 * Get display info for ingest status
 */
export function getStatusInfo(status: IngestStatus): {
  label: string;
  color: string;
  bgColor: string;
} {
  switch (status) {
    case 'pending':
      return { label: 'Pending', color: 'text-[var(--po-text-subtle)]', bgColor: 'bg-[var(--po-control)]' };
    case 'processing':
      return { label: 'Processing', color: 'text-[var(--po-accent)]', bgColor: 'bg-[color-mix(in_srgb,var(--po-accent)_12%,transparent)]' };
    case 'completed':
      return { label: 'Completed', color: 'text-[var(--po-success)]', bgColor: 'bg-[color-mix(in_srgb,var(--po-success)_12%,transparent)]' };
    case 'failed':
      return { label: 'Failed', color: 'text-[var(--po-danger)]', bgColor: 'bg-[color-mix(in_srgb,var(--po-danger)_12%,transparent)]' };
    case 'cancelled':
      return { label: 'Cancelled', color: 'text-[var(--po-text-subtle)]', bgColor: 'bg-[var(--po-control)]' };
    default:
      return { label: status, color: 'text-[var(--po-text-subtle)]', bgColor: 'bg-[var(--po-control)]' };
  }
}

/**
 * Get display info for ingest type
 */
export function getIngestTypeInfo(ingestType: IngestType): {
  label: string;
  icon: string;
} {
  switch (ingestType) {
    case 'pdf':
      return { label: 'PDF', icon: '📄' };
    case 'image':
      return { label: 'Image', icon: '🖼️' };
    case 'document':
      return { label: 'Document', icon: '📝' };
    case 'text':
      return { label: 'Text', icon: '📃' };
    case 'github':
      return { label: 'GitHub', icon: '🐙' };
    case 'notion':
      return { label: 'Notion', icon: '📝' };
    case 'gmail':
      return { label: 'Gmail', icon: '📧' };
    case 'google_drive':
      return { label: 'Google Drive', icon: '📁' };
    case 'google_sheets':
      return { label: 'Google Sheets', icon: '📗' };
    case 'google_docs':
      return { label: 'Google Docs', icon: '📘' };
    case 'google_calendar':
      return { label: 'Google Calendar', icon: '📅' };
    case 'airtable':
      return { label: 'Airtable', icon: '📊' };
    case 'linear':
      return { label: 'Linear', icon: '📐' };
    case 'web_page':
      return { label: 'Web Page', icon: '🌐' };
    default:
      return { label: ingestType, icon: '📦' };
  }
}

/**
 * Get status display text
 */
export function getStatusDisplayText(status: IngestStatus | 'uploading'): string {
  switch (status) {
    case 'uploading':
      return 'Uploading...';
    case 'pending':
      return 'Pending';
    case 'processing':
      return 'Processing...';
    case 'completed':
      return 'Completed';
    case 'failed':
      return 'Failed';
    case 'cancelled':
      return 'Cancelled';
    default:
      return 'Unknown Status';
  }
}

// === API Functions ===

/**
 * Get ingest service health status
 */
export async function getIngestHealth(): Promise<IngestHealthResponse> {
  return sendJson<IngestHealthResponse>(['ingest.health']);
}

/**
 * Submit file ingest task
 */
export async function submitFileIngest(
  params: FileIngestParams
): Promise<IngestSubmitResponse> {
  const accessToken = await getAccessToken();
  if (!accessToken) {
    throw new Error('Not authenticated');
  }

  const formData = new FormData();
  formData.append('project_id', params.projectId);

  if (params.mode) {
    formData.append('mode', params.mode);
  }
  if (params.ruleId !== undefined) {
    formData.append('rule_id', params.ruleId.toString());
  }
  const parentPath = params.parentPath ?? params.path;
  if (parentPath !== undefined) {
    formData.append('parent_path', parentPath);
  }
  if (params.jsonPath !== undefined) {
    formData.append('json_path', params.jsonPath);
  }

  for (const file of params.files) {
    formData.append('files', file);
  }

  // Route through the first-class Upload proxy to avoid CORS /
  // system-proxy issues.
  const response = await fetch('/api/upload?path=submit/file', {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${accessToken}`,
    },
    body: formData,
  });

  if (!response.ok) {
    const errorText = await response.text();
    throw new Error(`File upload failed: ${errorText}`);
  }

  return await response.json();
}

function _detectSaaSIngestType(url: string): IngestType {
  const lower = url.toLowerCase();
  if (lower.includes('github.com')) return 'github';
  if (lower.includes('notion.')) return 'notion';
  if (lower.includes('drive.google.com')) return 'google_drive';
  if (lower.includes('docs.google.com/spreadsheets')) return 'google_sheets';
  if (lower.includes('docs.google.com/document')) return 'google_docs';
  if (lower.includes('calendar.google.com')) return 'google_calendar';
  if (lower.includes('gmail.com') || lower.includes('mail.google.com')) return 'gmail';
  if (lower.includes('airtable.com')) return 'airtable';
  if (lower.includes('linear.app')) return 'linear';
  return 'web_page';
}

function _importJobStatusToIngestStatus(
  status: ImportJobCompatResponse['status'],
): IngestStatus {
  if (status === 'queued') return 'pending';
  if (status === 'running') return 'processing';
  return status;
}

/**
 * Submit SaaS/URL import task.
 *
 * Kept under the old Ingest name for compatibility; internally this creates
 * a first-class ImportJob.
 */
export async function submitSaaSIngest(
  params: SaaSIngestParams
): Promise<IngestSubmitResponse> {
  const job = await sendJson<ImportJobCompatResponse>(
    ['imports.create'],
    {
      body: JSON.stringify({
        project_id: params.projectId,
        source_url: params.url,
        name: params.name,
      }),
    },
  );

  return {
    items: [{
      task_id: job.id,
      source_type: 'url',
      ingest_type: _detectSaaSIngestType(job.source_url || params.url),
      status: _importJobStatusToIngestStatus(job.status),
    }],
    total: 1,
  };
}

/**
 * Get ingest task status
 */
export async function getIngestTask(
  taskId: string,
  sourceType: SourceType
): Promise<IngestTaskResponse> {
  return sendJson<IngestTaskResponse>(['ingest.read', taskId], undefined, `source_type=${sourceType}`);
}

/**
 * Batch query ingest task statuses
 */
export async function batchGetIngestTasks(
  tasks: BatchTaskQuery[]
): Promise<BatchTaskResponse> {
  return sendJson<BatchTaskResponse>(
    ['ingest.batch'],
    {
      body: JSON.stringify({ tasks }),
    },
  );
}

/**
 * Cancel an ingest task
 */
export async function cancelIngestTask(
  taskId: string,
  sourceType: SourceType
): Promise<void> {
  await sendJson(['ingest.remove', taskId], undefined, `source_type=${sourceType}`);
}

// === Polling Helper ===

/**
 * Poll ingest task until completion
 */
export async function pollIngestTask(
  taskId: string,
  sourceType: SourceType,
  onProgress?: (task: IngestTaskResponse) => void,
  intervalMs: number = 1000
): Promise<IngestTaskResponse> {
  return new Promise((resolve, reject) => {
    const poll = async () => {
      try {
        const task = await getIngestTask(taskId, sourceType);
        onProgress?.(task);

        if (isTerminalStatus(task.status)) {
          if (task.status === 'completed') {
            resolve(task);
          } else if (task.status === 'failed') {
            reject(new Error(task.error || 'Ingest failed'));
          } else {
            resolve(task); // cancelled
          }
        } else {
          setTimeout(poll, intervalMs);
        }
      } catch (error) {
        reject(error);
      }
    };

    poll();
  });
}

// === Legacy Compatibility (maps to old API) ===

// For backward compatibility with etlApi.ts consumers
export type ETLStatus = IngestStatus;
export type ETLTaskStatus = IngestTaskResponse;
export type UploadAndSubmitResponse = IngestSubmitResponse;
export type UploadAndSubmitItem = IngestSubmitItem;
export type ETLHealthResponse = IngestHealthResponse;

export const getETLHealth = getIngestHealth;
export const uploadAndSubmit = async (
  params: FileIngestParams & { accessToken?: string }
): Promise<IngestSubmitResponse> => {
  return submitFileIngest(params);
};
