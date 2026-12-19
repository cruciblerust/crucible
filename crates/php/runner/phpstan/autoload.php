<?php

declare(strict_types=1);

// PHPStan --autoload-file: its analyser resolves extension service classes
// before bootstrapFiles run, so the Crucible2\Runner namespace is registered
// here, from this runner folder.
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
