<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Composer\Autoload\ClassLoader;

/**
 * Which project files a test file reaches: the file itself, the `crucible.md`
 * scopes above it, and every file their class names lead to, and theirs in
 * turn. A name leads to the file Composer's loaders find for it (Composer is
 * the authority on where a class lives); a file outside the root or under
 * vendor/ is no node, since a package changes through composer.lock. A file
 * is read only when a closure walks into it, and once.
 */
final class Graph
{
    private const string SCOPE = 'crucible.md';

    /** @var array<string, list<string>> each file read ⇒ the project files it names */
    private array $edges = [];

    public function __construct(private readonly string $root) {}

    /**
     * Every file the test file reaches, itself first, relative to the root.
     *
     * @return array<string, true>
     */
    public function closure(string $test): array
    {
        $seen  = [];
        $queue = [$test, ...$this->scopes($test)];
        while ($queue !== []) {
            $file = array_shift($queue);
            if (isset($seen[$file])) {
                continue;
            }
            $seen[$file] = true;
            foreach ($this->edges[$file] ??= $this->read($file) as $next) {
                if (!isset($seen[$next])) {
                    $queue[] = $next;
                }
            }
        }

        return $seen;
    }

    /** @return list<string> the scope files from the root down to the test's folder */
    private function scopes(string $test): array
    {
        $found = [];
        $dir   = dirname($test);
        while (true) {
            $scope = $dir === '.' ? self::SCOPE : $dir . '/' . self::SCOPE;
            if (is_file($this->root . '/' . $scope)) {
                $found[] = $scope;
            }
            if ($dir === '.') {
                return $found;
            }
            $dir = dirname($dir);
        }
    }

    /** @return list<string> */
    private function read(string $file): array
    {
        $code = @file_get_contents($this->root . '/' . $file);
        if ($code === false) {
            return [];
        }
        if (str_ends_with($file, '.md')) {
            $code = Markdown::toPhp($code);
        } elseif (!str_ends_with($file, '.php')) {
            return [];
        }

        // `/` between folders on every system: Windows' realpath gives `\`.
        $root  = str_replace('\\', '/', $this->root);
        $files = [];
        foreach (References::in($code) as $class) {
            $found = self::find($class);
            $found = $found === null ? null : str_replace('\\', '/', $found);
            if ($found === null || !str_starts_with($found, $root . '/')) {
                continue;
            }
            $relative = substr($found, strlen($root) + 1);
            if (!str_starts_with($relative, 'vendor/') && $relative !== $file) {
                $files[] = $relative;
            }
        }

        return array_values(array_unique($files));
    }

    /** The file Composer's loaders find for the class; none without Composer. */
    private static function find(string $class): ?string
    {
        if (!class_exists(ClassLoader::class, false)) {
            return null;
        }
        foreach (ClassLoader::getRegisteredLoaders() as $loader) {
            $file = $loader->findFile($class);
            if (is_string($file)) {
                return realpath($file) ?: $file;
            }
        }

        return null;
    }
}
