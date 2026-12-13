<?php

declare(strict_types=1);

namespace Crucible2\Runner\Observe;

use Closure;
use Crucible2\Runner\Export;
use Crucible2\Runner\Shape;

/**
 * `--observe-types`: every class of the declared source loads with the
 * Observer's probes in it. A class loads through the project's own loaders,
 * with Files in place for as long as it does; a file required by its path,
 * and a function file Composer loads with the bootstrap, run as written.
 */
final class Run
{
    private static ?Closure $loader = null;

    private static int $depth = 0;

    /** @param list<string> $folders the declared source, relative to `$root` */
    public static function start(string $root, array $folders): void
    {
        // What the probes run, loaded before any probe does: a file of it
        // loaded while Files is in place would watch itself, and a check's
        // barrier refuses every load.
        foreach ([Observer::class, Deferred::class, Docs::class, Values::class, Files::class, Probes::class, Shape::class, Export::class] as $class) {
            class_exists($class);
        }

        // `/` between folders on every system: Windows' realpath gives `\`.
        $root    = str_replace('\\', '/', realpath($root) ?: $root);
        $roots   = array_map(static fn (string $folder): string => rtrim($root . '/' . $folder, '/') . '/', $folders);
        $probes  = new Probes();
        $rewrite = static function (string $path) use ($roots, $probes): ?string {
            if (!str_ends_with($path, '.php') || !self::under($path, $roots)) {
                return null;
            }
            $source = @file_get_contents($path);

            return $source === false ? null : $probes->rewrite($source);
        };

        self::$loader = static function (string $class) use ($rewrite): void {
            if (self::$depth++ === 0) {
                Files::install($rewrite);
            }
            try {
                foreach (spl_autoload_functions() as $loader) {
                    if ($loader === self::$loader) {
                        continue;
                    }
                    $loader($class);
                    if (class_exists($class, false) || interface_exists($class, false) || trait_exists($class, false) || enum_exists($class, false)) {
                        return;
                    }
                }
            } finally {
                if (--self::$depth === 0) {
                    Files::uninstall();
                }
            }
        };
        spl_autoload_register(self::$loader, true, true);
    }

    /** Stops watching and writes what was seen to `$path`. */
    public static function finish(string $path, string $root): void
    {
        if (self::$loader !== null) {
            spl_autoload_unregister(self::$loader);
            self::$loader = null;
        }
        Observer::write($path, $root);
    }

    /** @param list<string> $roots folders, each ending in `/` */
    private static function under(string $path, array $roots): bool
    {
        $path = str_starts_with($path, 'file://') ? substr($path, 7) : $path;
        // Composer names a file by way of its own folder: `vendor/composer/../../app/…`.
        $path = str_replace('\\', '/', realpath($path) ?: $path);
        foreach ($roots as $root) {
            if (str_starts_with($path, $root)) {
                return true;
            }
        }

        return false;
    }
}
