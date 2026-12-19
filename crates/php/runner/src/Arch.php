<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Error;
use PhpToken;
use RecursiveDirectoryIterator;
use RecursiveIteratorIterator;
use RuntimeException;

/**
 * The universe of arch rules: the classes, interfaces, traits and enums the
 * run's declared source holds, each with what its file references.
 *
 * The source is read as tokens and never loaded, so a rule sees what the code
 * says without running any of it. A reference is a name the code writes in a
 * class position, resolved the way PHP resolves it (the file's namespace and
 * imports); a method, constant, case, named argument or label spelled like a
 * class is none. A rule counts a reference only when it names a class of the
 * source, so built-ins and vendor never need listing.
 */
final class Arch
{
    /** Names after which a bare name is a member or a declaration, not a class. */
    private const array MEMBER = [
        T_OBJECT_OPERATOR, T_NULLSAFE_OBJECT_OPERATOR, T_DOUBLE_COLON, T_FUNCTION, T_CONST,
        T_CLASS, T_INTERFACE, T_TRAIT, T_ENUM, T_AS, T_GOTO, T_CASE, T_NAMESPACE,
    ];

    /** @var list<string>|null absolute folders; null until the run declares them */
    private static ?array $folders = null;

    private static string $root = '';

    /** @var array<string, array<string, mixed>>|null by lowercase name */
    private static ?array $classes = null;

    /**
     * The run's source: folders relative to `$root`, none when the run
     * declares none. A folder that is not there refuses the run.
     *
     * @param list<string> $folders
     */
    public static function declare(string $root, array $folders): void
    {
        self::$root    = rtrim($root, '/');
        self::$classes = null;
        self::$folders = [];
        foreach ($folders as $folder) {
            $path = self::$root . '/' . trim($folder, '/');
            if (!is_dir($path)) {
                throw new RuntimeException("the source names {$folder}, which is no folder under the root");
            }
            self::$folders[] = $path;
        }
    }

    /**
     * Every class of the source, read once per run.
     *
     * @return array<string, array{name: string, kind: string, final: bool, strict: bool, file: string, uses: list<string>}>
     */
    public static function classes(): array
    {
        if (self::$folders === null || self::$folders === []) {
            throw new Error('An arch rule reads the source the run declares, the code the project owns, and this run declares none.');
        }
        if (self::$classes !== null) {
            return self::$classes;
        }

        $files = [];
        foreach (self::$folders as $folder) {
            foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator($folder, RecursiveDirectoryIterator::SKIP_DOTS)) as $file) {
                if ($file->isFile() && $file->getExtension() === 'php') {
                    $files[] = $file->getPathname();
                }
            }
        }
        sort($files);

        $classes = [];
        foreach ($files as $path) {
            // A path as the run names it, `/` between folders on every system.
            $relative = str_replace('\\', '/', substr($path, strlen(self::$root) + 1));
            foreach (self::read((string) file_get_contents($path), $relative) as $class) {
                $classes[strtolower($class['name'])] = $class;
            }
        }

        return self::$classes = $classes;
    }

    /**
     * The source's class names a pattern targets: a bare namespace is a
     * prefix, `*` matches within one segment, `**` across segments, and a
     * class name targets itself. Case is PHP's: ignored.
     *
     * @return list<string> lowercase keys of classes()
     */
    public static function matching(string $pattern): array
    {
        $parts = array_map(
            static fn (string $part): string => match ($part) {
                '**'    => '.+',
                '*'     => '[^\\\\]+',
                default => preg_quote($part, '/'),
            },
            explode('\\', trim($pattern, '\\')),
        );
        $regex = '/^' . implode('\\\\', $parts) . '(\\\\.*)?$/i';

        return array_values(array_filter(array_keys(self::classes()), static fn (string $key): bool => preg_match($regex, $key) === 1));
    }

    /**
     * The classes one file declares, each with the file's references.
     *
     * @return list<array{name: string, kind: string, final: bool, strict: bool, file: string, uses: list<string>}>
     */
    private static function read(string $code, string $file): array
    {
        $tokens = array_values(array_filter(
            PhpToken::tokenize($code),
            static fn (PhpToken $token): bool => !$token->is([T_WHITESPACE, T_COMMENT, T_DOC_COMMENT, T_OPEN_TAG, T_CLOSE_TAG, T_INLINE_HTML]),
        ));
        $namespace = '';
        $imports   = [];
        $uses      = [];
        $declared  = [];
        $strict    = false;
        $depth     = 0;
        $count     = count($tokens);

        for ($at = 0; $at < $count; $at++) {
            $token    = $tokens[$at];
            $previous = $tokens[$at - 1] ?? null;
            $next     = $tokens[$at + 1] ?? null;

            if ($token->is(['{', T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES])) {
                $depth++;
            } elseif ($token->is('}')) {
                $depth--;
            } elseif ($token->is(T_DECLARE)) {
                $strict = $strict || self::declaresStrict($tokens, $at);
            } elseif ($token->is(T_NAMESPACE) && $next !== null && $next->is([T_STRING, T_NAME_QUALIFIED])) {
                $namespace = $next->text;
                $imports   = [];
                $at++;
            } elseif ($token->is(T_USE) && $depth === 0 && $next !== null && !$next->is('(')) {
                $at = self::imports($tokens, $at + 1, $imports, $uses);
            } elseif ($token->is([T_CLASS, T_INTERFACE, T_TRAIT, T_ENUM]) && $next !== null && $next->is(T_STRING)
                && ($previous === null || !$previous->is([T_DOUBLE_COLON, T_NEW]))) {
                $final = $token->is(T_ENUM);
                $abstract = false;
                $readonly = false;
                for ($back = $at - 1; $back >= 0 && $tokens[$back]->is([T_FINAL, T_ABSTRACT, T_READONLY]); $back--) {
                    $final = $final || $tokens[$back]->is(T_FINAL);
                    $abstract = $abstract || $tokens[$back]->is(T_ABSTRACT);
                    $readonly = $readonly || $tokens[$back]->is(T_READONLY);
                }
                $declared[] = [ltrim($namespace . '\\' . $next->text, '\\'), strtolower($token->text), $final, $abstract, $readonly, $at, $namespace, $imports];
                $at++;
            } elseif ($token->is(T_NAME_FULLY_QUALIFIED)) {
                $uses[] = substr($token->text, 1);
            } elseif ($token->is(T_NAME_RELATIVE)) {
                $uses[] = ltrim($namespace . '\\' . substr($token->text, strlen('namespace\\')), '\\');
            } elseif ($token->is(T_NAME_QUALIFIED)) {
                $uses[] = self::resolve($token->text, $namespace, $imports);
            } elseif ($token->is(T_STRING)
                && ($previous === null || !$previous->is(self::MEMBER) || ($previous->is(T_CASE) && $next !== null && $next->is(T_DOUBLE_COLON)))
                && ($next === null || !$next->is(':'))) {
                $uses[] = self::resolve($token->text, $namespace, $imports);
            }
        }

        $uses = array_values(array_unique(array_map(strtolower(...), $uses)));

        return array_map(
            static function (array $class) use ($strict, $file, $uses, $tokens, $code): array {
                $detail = self::detail($tokens, $class[5], $class[6], $class[7], $code);
                return [
                    'name'   => $class[0],
                    'kind'   => $class[1],
                    'final'  => $class[2],
                    'abstract' => $class[3],
                    'readonly' => $class[4],
                    'strict' => $strict,
                    'file'   => $file,
                    'uses'   => $uses,
                    ...$detail,
                ];
            },
            $declared,
        );
    }

    /**
     * The class's header and body facts for arch rules.
     *
     * @param list<PhpToken> $tokens
     * @param array<string, string> $imports
     * @return array<string, mixed>
     */
    private static function detail(array $tokens, int $at, string $namespace, array $imports, string $code): array
    {
        $name = $tokens[$at + 1]?->text ?? '';
        $count = count($tokens);
        $extends = [];
        $implements = [];
        $traits = [];
        $methods = [];
        $properties = [];
        $backing = null;
        $mode = null;
        $open = null;
        for ($i = $at + 2; $i < $count; $i++) {
            $t = $tokens[$i];
            if ($t->is(T_EXTENDS)) { $mode = 'extends'; continue; }
            if ($t->is(T_IMPLEMENTS)) { $mode = 'implements'; continue; }
            if ($t->is(':')) { $mode = null; if (($tokens[$i + 1] ?? null)?->is([T_STRING, T_ARRAY]) || ($tokens[$i + 1] ?? null)?->text === 'string' || ($tokens[$i + 1] ?? null)?->text === 'int') { $backing = $tokens[$i + 1]->text; $i++; } continue; }
            if ($t->is('{')) { $open = $i; break; }
            if ($mode !== null && $t->is([T_STRING, T_NAME_QUALIFIED, T_NAME_FULLY_QUALIFIED])) {
                $resolved = strtolower($t->is(T_NAME_FULLY_QUALIFIED) ? ltrim($t->text, '\\') : self::resolve($t->text, $namespace, $imports));
                if ($mode === 'extends') { $extends[] = $resolved; }
                elseif ($mode === 'implements') { $implements[] = $resolved; }
            }
        }
        if ($open !== null) {
            $depth = 0;
            $end = $count - 1;
            for ($i = $open; $i < $count; $i++) {
                if ($tokens[$i]->is('{')) { $depth++; }
                elseif ($tokens[$i]->is('}')) { $depth--; if ($depth === 0) { $end = $i; break; } }
            }
            $depth = 1;
            for ($i = $open + 1; $i < $end; $i++) {
                $t = $tokens[$i];
                if ($t->is('{')) { $depth++; continue; }
                if ($t->is('}')) { $depth--; continue; }
                if ($depth !== 1) { continue; }
                if ($t->is(T_USE)) {
                    $j = $i + 1;
                    while ($j < $end && !$tokens[$j]->is([';', '{'])) {
                        if ($tokens[$j]->is([T_STRING, T_NAME_QUALIFIED, T_NAME_FULLY_QUALIFIED])) {
                            $traits[] = strtolower($tokens[$j]->is(T_NAME_FULLY_QUALIFIED) ? ltrim($tokens[$j]->text, '\\') : self::resolve($tokens[$j]->text, $namespace, $imports));
                        }
                        $j++;
                    }
                    $i = $j > $i ? $j : $i + 1;
                } elseif ($t->is(T_FUNCTION)) {
                    $j = $i + 1;
                    if (($tokens[$j] ?? null)?->is('&')) { $j++; }
                    if (($tokens[$j] ?? null)?->is(T_STRING)) { $methods[] = $tokens[$j]->text; $i = $j; }
                } elseif ($t->is(T_VARIABLE)) {
                    $properties[] = ltrim($t->text, '$');
                }
            }
        }
        $undocumentedMethods = [];
        foreach ($methods as $method) {
            if (preg_match('/\/\*\*[\s\S]*?\*\/\s*(?:(?:public|protected|private|static|final|abstract|readonly)\s+)*function\s+&?\s*' . preg_quote($method, '/') . '\b/', $code) !== 1) {
                $undocumentedMethods[] = $method;
            }
        }
        $undocumentedProperties = [];
        foreach ($properties as $property) {
            if (preg_match('/\/\*\*[\s\S]*?\*\/\s*(?:(?:public|protected|private|static|readonly|var)\s+)*[^;{}]*\$' . preg_quote($property, '/') . '\b/', $code) !== 1) {
                $undocumentedProperties[] = $property;
            }
        }
        return [
            'extends' => $extends,
            'implements' => $implements,
            'traits' => $traits,
            'backing' => $backing,
            'methods' => $methods,
            'properties' => $properties,
            'undocumented_methods' => $undocumentedMethods,
            'undocumented_properties' => $undocumentedProperties,
        ];
    }

    /** @param list<PhpToken> $tokens `declare(strict_types=1)` at `$at` */
    private static function declaresStrict(array $tokens, int $at): bool
    {
        $text = '';
        for ($i = $at + 1; $i < count($tokens) && !$tokens[$i]->is(')'); $i++) {
            $text .= $tokens[$i]->text;
        }

        return preg_match('/(^\(|,)strict_types=1(,|$)/i', $text) === 1;
    }

    /**
     * A top-level `use` statement from `$at`: each import, grouped or not,
     * becomes an alias and a reference. `use function` and `use const` import
     * no class. Returns where the statement ends.
     *
     * @param list<PhpToken>        $tokens
     * @param array<string, string> $imports lowercase alias => name
     * @param list<string>          $uses
     */
    private static function imports(array $tokens, int $at, array &$imports, array &$uses): int
    {
        $classes = !$tokens[$at]->is([T_FUNCTION, T_CONST]);
        $prefix  = '';
        $name    = null;
        for (; $at < count($tokens) && !$tokens[$at]->is(';'); $at++) {
            $token = $tokens[$at];
            if ($token->is([T_STRING, T_NAME_QUALIFIED, T_NAME_FULLY_QUALIFIED]) && $name === null) {
                $name = $prefix . ltrim($token->text, '\\');
            } elseif ($token->is(T_NS_SEPARATOR) && $name !== null) {
                $prefix = $name . '\\';
                $name   = null;
            } elseif ($token->is(T_AS) && $name !== null && isset($tokens[$at + 1])) {
                $at++;
                if ($classes) {
                    $imports[strtolower($tokens[$at]->text)] = $name;
                    $uses[] = $name;
                }
                $name = null;
            } elseif ($token->is([',', '}'])) {
                if ($name !== null && $classes) {
                    $imports[strtolower(self::last($name))] = $name;
                    $uses[] = $name;
                }
                $name = null;
            }
        }
        if ($name !== null && $classes) {
            $imports[strtolower(self::last($name))] = $name;
            $uses[] = $name;
        }

        return $at;
    }

    /** @param array<string, string> $imports */
    private static function resolve(string $name, string $namespace, array $imports): string
    {
        $first = strtolower(explode('\\', $name)[0]);
        if (isset($imports[$first])) {
            return $imports[$first] . substr($name, strlen($first));
        }

        return ltrim($namespace . '\\' . $name, '\\');
    }

    private static function last(string $name): string
    {
        $at = strrpos($name, '\\');

        return $at === false ? $name : substr($name, $at + 1);
    }
}
