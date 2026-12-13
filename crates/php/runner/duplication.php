<?php

declare(strict_types=1);

/*
 * The clones phpcpd-next finds in a project, as the facts a duplication check
 * presents: crucible judges them against the check's `max`.
 *
 *     php duplication.php <root> <bootstrap> <settings>
 *
 * <bootstrap> is the project's autoloader, which reaches its own phpcpd-next;
 * crucible carries none. <settings> is the check's JSON: `paths`, and
 * phpcpd's own `preset`, `minTokens`, `minLines` and `exclude`, each left to
 * phpcpd's default when absent.
 *
 * A `.crucible.md` test file is code: it is scanned as the PHP it compiles to
 * (Markdown::toPhp), each line on its Markdown line, from a folder of this
 * scan's own, and a clone in it is named by its `.md` file.
 *
 * Writes `{"clones": N, "places": ["L lines duplicated across a:1 ↔ b:9", ...]}`
 * to stdout and exits 0; why there is no answer goes to stderr, exit 2.
 */

use LucianoPereira\PhpcpdNext\Phpcpd;
use LucianoPereira\PhpcpdNext\Util\FileFinder;

if ($argc !== 4) {
    fwrite(STDERR, "usage: php duplication.php <root> <bootstrap> <settings>\n");
    exit(2);
}

[, $root, $bootstrap, $json] = $argv;
$settings = json_decode($json, true);
if (!is_array($settings) || !is_array($settings['paths'] ?? null)) {
    fwrite(STDERR, "the settings are no JSON object with `paths`\n");
    exit(2);
}

chdir($root);
if ($bootstrap !== '') {
    require $bootstrap;
}
require __DIR__ . '/src/Markdown.php';

if (!class_exists(Phpcpd::class)) {
    fwrite(STDERR, "the duplication check needs phpcpd-next in the project: composer require --dev phpcpd-next/phpcpd\n");
    exit(2);
}

/** The suffix a compiled Markdown test file carries in the scan, and only it. */
const COMPILED = '.crucible.md.php';

$paths   = array_values(array_map('strval', $settings['paths']));
$exclude = array_values(array_map('strval', $settings['exclude'] ?? []));

// Found by phpcpd's own finder, so its excludes and default pruning hold for them as for the PHP.
$markdown = (new FileFinder())->find(array_map(static fn (string $path): string => $root . '/' . $path, $paths), ['.crucible.md'], $exclude);
$folder   = null;
if ($markdown !== []) {
    $folder = sys_get_temp_dir() . '/crucible-duplication-' . bin2hex(random_bytes(6));
    foreach ($markdown as $file) {
        $target = $folder . '/' . substr($file, strlen($root) + 1) . '.php';
        if (!is_dir(dirname($target))) {
            mkdir(dirname($target), 0o777, true);
        }
        file_put_contents($target, \Crucible2\Runner\Markdown::toPhp((string) file_get_contents($file)));
    }
}

try {
    $clones = Phpcpd::detect(
        paths: $folder === null ? $paths : [...$paths, $folder],
        minLines: isset($settings['minLines']) ? (int) $settings['minLines'] : null,
        minTokens: isset($settings['minTokens']) ? (int) $settings['minTokens'] : null,
        exclude: $exclude,
        suffixes: $folder === null ? ['.php'] : ['.php', COMPILED],
        preset: isset($settings['preset']) ? (string) $settings['preset'] : null,
    );
} finally {
    if ($folder !== null) {
        $entries = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($folder, FilesystemIterator::SKIP_DOTS), RecursiveIteratorIterator::CHILD_FIRST);
        foreach ($entries as $entry) {
            $entry->isDir() ? rmdir($entry->getPathname()) : unlink($entry->getPathname());
        }
        rmdir($folder);
    }
}

$places = [];
foreach ($clones->clones() as $clone) {
    $where = [];
    foreach ($clone->files() as $file) {
        // `/` between folders on every system: phpcpd names a file with Windows' `\`.
        $name = str_replace('\\', '/', $file->name);
        $in   = $folder === null ? null : str_replace('\\', '/', $folder);
        $at   = str_replace('\\', '/', $root);
        if ($in !== null && str_starts_with($name, $in . '/') && str_ends_with($name, COMPILED)) {
            $name = substr($name, strlen($in) + 1, -strlen('.php'));
        } elseif (str_starts_with($name, $at . '/')) {
            $name = substr($name, strlen($at) + 1);
        }
        $where[] = $name . ':' . $file->startLine;
    }
    $places[] = sprintf('%d lines duplicated across %s', $clone->numberOfLines(), implode(' ↔ ', $where));
}

echo json_encode(['clones' => $clones->count(), 'places' => $places], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE), "\n";
