"""Shared lexer and UI boundary rules for Swift and Kotlin source.

These checks catch direct native service dependencies, including aliases,
on a checkout without generated bindings. They do not infer arbitrary types.
"""
from functools import lru_cache
from pathlib import Path
import re

MOBILE = Path(__file__).resolve().parents[1]


def source_code(source: str, language: str) -> str:
    """Mask literals and nested comments. Preserve executable interpolation and line numbers."""
    out = list(source)
    n = len(source)

    def hide(start, end):
        for j in range(start, min(end, n)):
            if source[j] != '\n':
                out[j] = ' '

    def comment(i):
        start = i
        depth = 1
        i += 2
        while i < n and depth:
            if source.startswith('/*', i):
                depth += 1
                i += 2
            elif source.startswith('*/', i):
                depth -= 1
                i += 2
            else:
                i += 1
        hide(start, i)
        return i

    def literal(i, quote, hashes):
        end = quote + hashes
        start = i
        i += len(end)
        raw_kotlin = language == 'kt' and quote == '"""'
        escape = '\\' + hashes
        interpolation = '$' + '{' if language == 'kt' else escape + '('
        while i < n:
            if source.startswith(end, i):
                i += len(end)
                break
            if quote != "'" and source.startswith(interpolation, i):
                i += len(interpolation)
                hide(start, i)
                i = code(i, '{}' if language == 'kt' else '()')
                start = i
            elif not raw_kotlin and source.startswith(escape, i):
                i += len(escape) + 1
            else:
                i += 1
        hide(start, i)
        return i

    def code(i, pair=''):
        depth = 1
        while i < n:
            if source.startswith('//', i):
                line_end = source.find('\n', i)
                line_end = n if line_end < 0 else line_end
                hide(i, line_end)
                i = line_end
            elif source.startswith('/*', i):
                i = comment(i)
            elif source[i] == "'" and language == 'kt':
                i = literal(i, "'", '')
            elif source[i] == '"' or (source[i] == '#' and language == 'swift'):
                j = i
                while j < n and source[j] == '#':
                    j += 1
                if j == n or source[j] != '"':
                    i = j
                    continue
                quote = '"""' if source.startswith('"""', j) else '"'
                i = literal(i, quote, source[i:j])
            else:
                if pair and source[i] == pair[0]:
                    depth += 1
                elif pair and source[i] == pair[1]:
                    depth -= 1
                    if not depth:
                        hide(i, i + 1)
                        return i + 1
                i += 1
        return i

    code(0)
    return ''.join(out)


@lru_cache(maxsize=1)
def bridge_handles():
    """Derive UniFFI object names from the schema that generates both bindings."""
    objects = set()
    for file in (MOBILE / 'bridge/src').rglob('*.rs'):
        objects.update(re.findall(
            r'#\[derive\([^\]]*\buniffi::Object\b[^\]]*\)\]\s*'
            r'(?:#\[[^\]]+\]\s*|///[^\n]*\n\s*)*pub\s+struct\s+(\w+)',
            file.read_text(encoding='utf-8'),
        ))
    if 'Mobile' not in objects or 'LiveChat' not in objects:
        raise ValueError('Unable to locate the UniFFI object declarations')
    return {name + suffix for name in objects for suffix in ('', 'Interface', 'Protocol')}


# Keep callbacks, presentation values, pure Markdown helpers and legitimate
# view-model methods (e.g. openChat, retry, selectDisplay) outside this set.
SERVICE_TYPES = {
    'CoreBackend', 'SampleBackend', 'Backend', 'ChatHandle', 'ChatService',
    'FileBrowser', 'ScreenService', 'AccessDirectory', 'PersonalDirectory',
    'AccountService', 'ServerAgentDirectory', 'CoreChatHandle', 'SampleChatHandle',
    'Core', 'SampleData', 'SampleWorkspace', 'SampleChats', 'CoreChatReader',
    'ComputerDirectory', 'PersonalHistory', 'PersonalAgents', 'ComputerAdmin',
    'ComputerProvisioning', 'ChatEditing', 'TerminalService', 'LocalContent',
    'ChatSubmissionRetry', 'ChatSelection', 'FileWatch', 'PushRegistration',
}
DIRECT_CALLS = {
    'followPersonalHistory', 'nextHistory', 'stopHistory', 'historyFeed',
    'accessDevices', 'agentFeed', 'nextAgents', 'stopFollowing', 'machineSnapshot',
    'sessionPage', 'openScreen', 'controlState', 'takeFrame', 'readUpdate',
    'listFiles', 'readFile', 'editFile', 'watchFile', 'nextChange', 'fileAccountScope',
    'createCloudComputer', 'sendWorkspaceFiles', 'updatePush', 'updateActivity',
    'probeStatus', 'computerInfo', 'installSecureStore', 'debugDemoAgents', 'revoke',
}
TOKEN = re.compile(r'\w+|::|\S')


def check_view(code: str, path: Path) -> list[str]:
    """Inspect tokens, including qualified references split over several lines."""
    issues = []
    handles = bridge_handles() | SERVICE_TYPES
    # Exclude package components such as androidx.core.* from property checks.
    tokens = []
    for number, line in enumerate(code.splitlines(), 1):
        words = TOKEN.findall(line.replace('`', ''))
        if not words or words[0] == 'package':
            continue
        if words[0] == 'import':
            if words[1:5] == ['uniffi', '.', 'po_mobile', '.'] and words[5:6] == ['*']:
                issues.append(f'{path}:{number}: import bridge value types explicitly')
            for word in words[1:]:
                if word in handles or word in DIRECT_CALLS:
                    issues.append(f'{path}:{number}: view imports a service ({word})')
                    break
            continue
        tokens.extend((word, number) for word in words)

    for i, (word, number) in enumerate(tokens):
        previous = tokens[i - 1][0] if i else ''
        following = tokens[i + 1][0] if i + 1 < len(tokens) else ''
        if word in handles:
            issues.append(f'{path}:{number}: view holds a service type ({word})')
        elif word == 'personalAgents' and i >= 2 and tokens[i - 2][0] == 'capabilities':
            continue
        elif word == 'isSample' or (word in ('backend', 'core', 'personalAgents') and previous in ('.', '::')):
            issues.append(f'{path}:{number}: use feature capabilities instead of {word}')
        elif word in DIRECT_CALLS and (previous in ('.', '::') or following in ('(', '{')):
            issues.append(f'{path}:{number}: dispatch {word} through a feature controller')
    return issues
