<?php

declare(strict_types=1);

// crucible's dependency graph reader: the files each test file reaches, as
// the PHP runner's Graph computes them (classes through Composer's loaders,
// the test document, and its crucible.md scopes). crucible starts it once per
// run that asks for fingerprints:
//
//   php graph.php <project root> <bootstrap or "">
//
// STDIN is `{"tests": [...]}`; STDOUT is `{"closures": {test: [files...]}}`.
// Exit 0 with the answer; exit 2 when it could not run, stderr says why.

spl_autoload_register(static function (string $class): void {
    $prefix = 'Crucible2\\Runner\\';
    if (str_starts_with($class, $prefix)) {
        require __DIR__ . '/src/' . str_replace('\\', '/', substr($class, strlen($prefix))) . '.php';
    }
});

ini_set('display_errors', 'stderr');
error_reporting(E_ALL);

if ($argc !== 3) {
    fwrite(STDERR, "usage: php graph.php <root> <bootstrap>\n");
    exit(2);
}
[, $root, $bootstrap] = $argv;

try {
    if (!chdir($root)) {
        throw new RuntimeException("cannot enter {$root}");
    }
    if ($bootstrap !== '') {
        require $bootstrap;
    }
    $asked = json_decode((string) stream_get_contents(STDIN), true, flags: JSON_THROW_ON_ERROR);
    $graph = new Crucible2\Runner\Graph((string) getcwd());
    $closures = [];
    foreach ($asked['tests'] as $test) {
        $closures[$test] = array_keys($graph->closure($test));
    }
    echo json_encode(['closures' => (object) $closures], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES), "\n";
} catch (Throwable $e) {
    fwrite(STDERR, 'crucible graph: ' . $e->getMessage() . "\n");
    exit(2);
}
