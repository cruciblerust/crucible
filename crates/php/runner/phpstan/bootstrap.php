<?php

declare(strict_types=1);

// PHPStan bootstrap for Crucible's PHP runner: autoload the runner's classes
// from the installed runner folder, and expose the declared PHPUnit names when
// the project has no real PHPUnit.
spl_autoload_register(static function (string $class): void {
    $prefix = 'Crucible2\\Runner\\';
    if (!str_starts_with($class, $prefix)) {
        return;
    }
    $file = __DIR__ . '/../src/' . str_replace('\\', '/', substr($class, strlen($prefix))) . '.php';
    if (is_file($file)) {
        require $file;
    }
});

$declared = __DIR__ . '/../../.crucible.cache/declared-names.json';
$names = [];
if (is_file($declared)) {
    $data = json_decode((string) file_get_contents($declared), true);
    if (is_array($data) && isset($data['declared']) && is_array($data['declared'])) {
        $names = $data['declared'];
    }
}
if (class_exists('PHPUnit\\Framework\\TestCase', false) === false && ($names === [] || in_array('phpunit', $names, true))) {
    try {
        \Crucible2\Runner\PhpUnit\Names::install(['phpunit']);
    } catch (Throwable) {
        // Real PHPUnit or a conflicting declaration: leave it to the project.
    }
}
