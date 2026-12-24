import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { AgentLauncherIcon, ProviderMark } from '@/features/ade/agentMarks';
import { EmptyFolderOnboardingCard } from '@/features/ade/drawer/DrawerFilesExtras';

const maskOf = (el: Element | null) => (el as HTMLElement | null)?.style.maskImage ?? '';

describe('Web provider marks', () => {
  it.each([
    ['codex', 'openai', 'chatgpt-mark'],
    ['hosted', 'puppyone', 'built-in-agent'],
    ['claude', 'claude-code', 'claude-code'],
    ['copilot', 'github-copilot', 'github-copilot'],
    ['agy', 'antigravity', 'antigravity-monochrome'],
  ])('uses one monochrome asset for %s across adapters', (id, alias, file) => {
    const { container } = render(<>
      <ProviderMark id={id} />
      <ProviderMark id={alias} placement="title" />
    </>);
    const [row, title] = container.querySelectorAll<HTMLElement>('.ade-agent-mask');
    expect(maskOf(row)).toContain('/icons/agents/' + file + '.svg');
    expect(maskOf(title)).toBe(maskOf(row));
    expect(row.style.width).toBe('16px');
    expect(title.style.width).toBe('14px');
    expect(container.querySelectorAll('[data-navigation]')).toHaveLength(2);
    expect(container.querySelector('img')).toBeNull();
  });

  it('keeps brand artwork available in the chooser', () => {
    const { container } = render(<AgentLauncherIcon brand="hosted" dark={false} compact />);
    expect(container.querySelector('img')?.getAttribute('src')).toBe('/icons/agents/built-in-agent.svg');
    expect((container.firstElementChild as HTMLElement).style.opacity).toBe('1');
  });
});

describe('empty folder (desktop files_browser/empty_state.rs)', () => {
  it('offers the desktop default kinds, Folder, then Upload files and the drop hint', () => {
    const onCreateFile = vi.fn();
    const onCreateFolder = vi.fn();
    const onUploadClick = vi.fn();
    const { container } = render(
      <EmptyFolderOnboardingCard
        onCreateFile={onCreateFile}
        onCreateFolder={onCreateFolder}
        onUploadClick={onUploadClick}
      />,
    );
    const rows = Array.from(container.querySelectorAll('.ade-empty-folder-row')).map(row => row.textContent);
    expect(rows).toEqual(['Markdown', 'CSV', 'HTML', 'Whiteboard', 'Folder', 'Upload files']);
    expect(screen.getByText('This folder is empty')).toBeTruthy();
    expect(screen.getByText('Or drop files here')).toBeTruthy();
    expect(container.querySelector('.ade-empty-folder-rule')).toBeTruthy();

    fireEvent.click(screen.getByText('Whiteboard'));
    expect(onCreateFile).toHaveBeenCalledWith('untitled.excalidraw', expect.stringContaining('"type": "excalidraw"'));
    fireEvent.click(screen.getByText('Folder'));
    expect(onCreateFolder).toHaveBeenCalled();
    fireEvent.click(screen.getByText('Upload files'));
    expect(onUploadClick).toHaveBeenCalled();
  });

  it('a read-only folder shows the heading alone', () => {
    const { container } = render(
      <EmptyFolderOnboardingCard canEdit={false} onCreateFile={vi.fn()} onCreateFolder={vi.fn()} onUploadClick={vi.fn()} />,
    );
    expect(screen.getByText('This folder is empty')).toBeTruthy();
    expect(container.querySelectorAll('button')).toHaveLength(0);
    expect(container.querySelector('.ade-empty-folder-hint')).toBeNull();
  });
});
