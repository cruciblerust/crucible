<?php

declare(strict_types=1);

// crucible's PHP runner: runs one .crucible.md file, or the tests written
// inside one .php file of the project's source (Inline), and writes its events
// to STDOUT, one JSON line each. crucible starts it, one process per file,
// with the project's own php:
//
//   php runner.php <rules.json> <bootstrap or ""> <project root> <file, relative to the root> <declared> <source> <filter> <coverage> <observe> <browser>
//
// <declared> is the run's foreign-name declarations, comma-separated, or ""
// for none (PhpUnit\Names). <source> is the folders that hold the code the
// project owns, relative to the root, comma-separated, or "" for none: the
// universe of arch rules (Arch) and of coverage. <filter> is the pattern a
// test's id must match to run, or "" for every test (Filter). <coverage> is
// the file the lines each test ran are written to, or "" for none
// (Coverage); a php that loads no coverage driver cannot run the file.
// <observe> is the file the types each source function was called with and
// returned are written to, or "" for none (Observe\Run): the source's classes
// then load with probes in them. <browser> is the class that answers a page's
// requests, or "" when the run drives no browser (Browser\Names): the runner
// then answers Crucible's browser names, and crucible drives the pages.
//
// STDIN carries crucible's answers to what the runner asks it (Binary): to
// run a file alone, to wake a wait when a path changes, and what a browser
// call did, with the page's requests in between. A STDIN that ends
// is a run with no crucible to answer, so the runner goes on without.
//
// Exit 0: the file ran and every test reported. Exit 2: the file could not be
// read or loaded, and stderr says why; no test reported, so there is no verdict.

spl_autoload_register(static function (string $class): void {
    $prefix = 'Crucible2\\Runner\\';
    if (str_starts_with($class, $prefix)) {
        require __DIR__ . '/src/' . str_replace('\\', '/', substr($class, strlen($prefix))) . '.php';
    }
});
require __DIR__ . '/functions.php';

if ($argc !== 11) {
    fwrite(STDERR, "usage: php runner.php <rules.json> <bootstrap> <root> <file> <declared> <source> <filter> <coverage> <observe> <browser>\n");
    exit(2);
}
[, $rulesFile, $bootstrap, $root, $file, $declared, $source, $filter, $coverageFile, $observeFile, $browser] = $argv;

// Test output goes to the test's buffer and PHP's own messages to stderr, so
// STDOUT carries events alone.
ini_set('display_errors', 'stderr');
ini_set('log_errors', '0');
error_reporting(E_ALL);

try {
    $rules = json_decode((string) file_get_contents($rulesFile), true, flags: JSON_THROW_ON_ERROR);
    $events = new Crucible2\Runner\Events(STDOUT, $rules);
    Crucible2\Runner\Binary::$events = $events;
    if (!chdir($root)) {
        throw new RuntimeException("cannot enter {$root}");
    }
    $folders = $source === '' ? [] : explode(',', $source);
    Crucible2\Runner\Arch::declare(getcwd(), $folders);
    $coverage = $coverageFile === '' ? null : new Crucible2\Runner\Coverage(getcwd(), $folders, $coverageFile);
    // Before the bootstrap, so the project's classes find them as they load.
    Crucible2\Runner\PhpUnit\Names::install($declared === '' ? [] : explode(',', $declared));
    if ($browser !== '') {
        Crucible2\Runner\Browser\Names::install($browser);
    }
    if ($bootstrap !== '') {
        require $bootstrap;
    }
    // After the bootstrap, so its loaders are there to ask and the probes' loader asks first.
    if ($observeFile !== '') {
        Crucible2\Runner\Observe\Run::start(getcwd(), $folders);
    }
    $rawExcludes = (string) getenv('CRUCIBLE_EXCLUDE_FILTERS');
    $excludes = $rawExcludes === '' ? [] : explode("\x1f", $rawExcludes);
    $rawSelection = (string) getenv('CRUCIBLE_SELECTION');
    $selection = $rawSelection === '' ? null : json_decode($rawSelection, true, flags: JSON_THROW_ON_ERROR);
    $listOnly = getenv('CRUCIBLE_LIST_ONLY') === '1';
    $rawLine = (string) getenv('CRUCIBLE_LINE');
    $line = $rawLine === '' ? null : (int) $rawLine;
    $headingGroup = (string) getenv('CRUCIBLE_HEADING_GROUP');
    $run = new Crucible2\Runner\Runner($events, getcwd(), $filter === '' && $excludes === [] ? null : new Crucible2\Runner\Filter($filter === '' ? '*' : $filter, $excludes), $coverage, $selection, $listOnly, $line, $headingGroup === '' ? null : $headingGroup);
} catch (Throwable $e) {
    fwrite(STDERR, 'crucible runner: ' . $e->getMessage() . "\n");
    exit(2);
}

$code = $run->file($file);
try {
    $coverage?->write();
    if ($observeFile !== '') {
        Crucible2\Runner\Observe\Run::finish($observeFile, getcwd());
    }
} catch (Throwable $e) {
    fwrite(STDERR, 'crucible runner: ' . $e->getMessage() . "\n");
    exit(2);
}
exit($code);
