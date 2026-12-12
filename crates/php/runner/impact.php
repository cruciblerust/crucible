<?php

declare(strict_types=1);

// crucible's impact reader: which test files reach a changed file. crucible
// starts it once per run that selects by change, with the project's php:
//
//   php impact.php <project root> <bootstrap or "">
//
// STDIN is one JSON object, `{"tests": [...], "changed": [...]}`, paths
// relative to the root; STDOUT is `{"selected": [...]}`, the test files whose
// closure (Graph) holds a changed file, in the order given. The bootstrap is
// the project's autoloader: its loaders say where each class lives. Nothing
// of the application is booted.
//
// Exit 0 with the answer; exit 2 when it could not read, and stderr says why.

spl_autoload_register(static function (string $class): void {
    $prefix = 'Crucible2\\Runner\\';
    if (str_starts_with($class, $prefix)) {
        require __DIR__ . '/src/' . str_replace('\\', '/', substr($class, strlen($prefix))) . '.php';
    }
});

ini_set('display_errors', 'stderr');
error_reporting(E_ALL);

if ($argc !== 3) {
    fwrite(STDERR, "usage: php impact.php <root> <bootstrap>\n");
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

    $changed  = array_fill_keys($asked['changed'], true);
    $selected = [];
    foreach ($asked['tests'] as $test) {
        if (array_intersect_key($graph->closure($test), $changed) !== []) {
            $selected[] = $test;
        }
    }
    echo json_encode(['selected' => $selected], JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES), "\n";
} catch (Throwable $e) {
    fwrite(STDERR, 'crucible impact: ' . $e->getMessage() . "\n");
    exit(2);
}
