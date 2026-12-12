<?php

declare(strict_types=1);

namespace Crucible2\Runner\Observe;

use Closure;
use Crucible2\Runner\Shape;
use Error;
use PhpToken;
use ReflectionClass;
use ReflectionFunctionAbstract;
use ReflectionMethod;

/**
 * What a function's docblock says its parameters and return are, read as
 * PHPStan reads them: `@phpstan-` over `@psalm-` over the plain tag, a tag
 * the method does not restate inherited from the class or interface it
 * overrides, each name resolved in the file the tag is written in. A slot is
 * left out when its type names a template or a type alias (declared on the
 * function, its class, or any class whose docblock it inherits), `self`,
 * `static`, `parent` or `$this`, or uses syntax Shape does not read: only what
 * can be checked against a value is kept.
 */
final class Docs
{
    /** @var array<string, array{string, array<string, string>}> file => [namespace, lowercased alias => class] */
    private static array $files = [];

    /**
     * @param array<string, array{string, Closure(mixed, string): ?string}> $parameters name => [as written, check]
     * @param ?array{string, Closure(mixed, string): ?string}              $return
     */
    private function __construct(
        public readonly array $parameters,
        public readonly ?array $return,
    ) {}

    public static function of(ReflectionFunctionAbstract $function): self
    {
        $docs       = self::docs($function);
        $templates  = self::templates($function, $docs);
        $parameters = [];
        foreach ($function->getParameters() as $parameter) {
            if ($parameter->isVariadic()) {
                continue;
            }
            $name = $parameter->getName();
            $read = self::slot($docs, $templates, static fn (string $doc): ?string => self::param($doc, $name));
            if ($read !== null) {
                $parameters[$name] = $read;
            }
        }

        return new self($parameters, self::slot($docs, $templates, self::returnOf(...)));
    }

    /**
     * @param list<array{string, string, string}> $docs     doc, file, the docblock of the class it is written in
     * @param list<string>                        $templates
     * @param Closure(string): ?string            $read
     *
     * @return ?array{string, Closure(mixed, string): ?string}
     */
    private static function slot(array $docs, array $templates, Closure $read): ?array
    {
        foreach ($docs as [$doc, $file]) {
            $written = $read($doc);
            if ($written === null || $written === '') {
                continue;
            }
            $bare = (string) preg_replace('/\'(?:[^\'\\\\]|\\\\.)*\'|"(?:[^"\\\\]|\\\\.)*"/', "''", $written);
            if (preg_match('/(?<![\w\\\\-])(self|static|parent|\$this)(?![\w-])/', $bare) === 1) {
                return null;
            }
            foreach ($templates as $template) {
                if (preg_match('/(?<![\w\\\\$-])' . preg_quote($template, '/') . '(?![\w\\\\-])/', $bare) === 1) {
                    return null;
                }
            }
            try {
                return [$written, Shape::loose(self::resolve($written, $file))];
            } catch (Error) {
                return null;
            }
        }

        return null;
    }

    /**
     * The function's docblock, then each it inherits from, with the file each
     * is written in and the docblock of its class.
     *
     * @return list<array{string, string, string}>
     */
    private static function docs(ReflectionFunctionAbstract $function): array
    {
        if (!$function instanceof ReflectionMethod) {
            return [[(string) $function->getDocComment(), (string) $function->getFileName(), '']];
        }
        $class = $function->getDeclaringClass();
        $docs  = [[(string) $function->getDocComment(), (string) $function->getFileName(), (string) $class->getDocComment()]];
        $above = $class->getParentClass() instanceof ReflectionClass ? [$class->getParentClass()] : [];
        foreach ([...$above, ...$class->getInterfaces()] as $ancestor) {
            if ($ancestor->hasMethod($function->getName())) {
                $inherited = $ancestor->getMethod($function->getName());
                $owner     = $inherited->getDeclaringClass();
                $docs[]    = [(string) $inherited->getDocComment(), (string) $owner->getFileName(), (string) $owner->getDocComment()];
            }
        }

        return $docs;
    }

    /**
     * The names that stand for a type only PHPStan can fill in: templates and
     * local type aliases.
     *
     * @param list<array{string, string, string}> $docs
     *
     * @return list<string>
     */
    private static function templates(ReflectionFunctionAbstract $function, array $docs): array
    {
        $text = '';
        foreach ($docs as [$doc, , $classDoc]) {
            $text .= $doc . "\n" . $classDoc . "\n";
        }
        preg_match_all('/@(?:phpstan-|psalm-)?template(?:-covariant|-contravariant)?\s+(\w+)/', $text, $templates);
        preg_match_all('/@(?:phpstan|psalm)-type\s+(\w+)|@(?:phpstan|psalm)-import-type\s+(\w+)(?:\s+from\s+\S+)?(?:\s+as\s+(\w+))?/', $text, $aliases);

        $names = $templates[1];
        foreach ($aliases[1] as $index => $local) {
            $names[] = $local !== '' ? $local : ($aliases[3][$index] !== '' ? $aliases[3][$index] : $aliases[2][$index]);
        }

        return array_values(array_unique($names));
    }

    private static function param(string $doc, string $name): ?string
    {
        foreach (['@phpstan-param', '@psalm-param', '@param'] as $wanted) {
            foreach (self::tags($doc) as [$tag, $text]) {
                if ($tag !== $wanted) {
                    continue;
                }
                $type = self::leadingType($text);
                $rest = ltrim(substr($text, strlen($type)));
                if (preg_match('/^(?:\.\.\.)?&?\$' . $name . '\b/', $rest) === 1) {
                    return $type;
                }
            }
        }

        return null;
    }

    private static function returnOf(string $doc): ?string
    {
        foreach (['@phpstan-return', '@psalm-return', '@return'] as $wanted) {
            foreach (self::tags($doc) as [$tag, $text]) {
                if ($tag === $wanted) {
                    return self::leadingType($text);
                }
            }
        }

        return null;
    }

    /**
     * Each tag of the docblock with its text on one line.
     *
     * @return list<array{string, string}>
     */
    private static function tags(string $doc): array
    {
        $doc   = (string) preg_replace(['#^\s*/\*\*#', '#\*/\s*$#', '#^\s*\*\s?#m'], '', $doc);
        $parts = preg_split('/(?=^\s*@[a-z-]+)/m', $doc) ?: [];
        $tags  = [];
        foreach ($parts as $part) {
            if (preg_match('/^\s*(@[a-z-]+)\s+(.*)$/s', $part, $match) === 1) {
                $tags[] = [$match[1], trim((string) preg_replace('/\s+/', ' ', $match[2]))];
            }
        }

        return $tags;
    }

    /** The type opening a tag's text: brackets balanced, a space kept only after `:`, `,` or `|`, or before `|`. */
    private static function leadingType(string $text): string
    {
        $depth = 0;
        $type  = '';
        for ($i = 0, $length = strlen($text); $i < $length; $i++) {
            $char = $text[$i];
            if (str_contains('<{([', $char)) {
                $depth++;
            } elseif (str_contains('>})]', $char)) {
                $depth--;
            } elseif (ctype_space($char) && $depth <= 0) {
                $before = rtrim($type);
                if (str_ends_with($before, ':') || str_ends_with($before, ',') || str_ends_with($before, '|') || str_starts_with(ltrim(substr($text, $i)), '|')) {
                    $type .= $char;

                    continue;
                }

                break;
            }
            $type .= $char;
        }

        return trim($type);
    }

    /**
     * The type with every class name fully qualified as the file reads it. A
     * quoted string, a shape's key and a keyword are left as they are.
     */
    private static function resolve(string $type, string $file): string
    {
        [$namespace, $imports] = self::$files[$file] ??= self::context($file);

        return (string) preg_replace_callback(
            '/\'(?:[^\'\\\\]|\\\\.)*\'|"(?:[^"\\\\]|\\\\.)*"|(?<![\w\\\\$-])\\\\?[A-Za-z_]\w*(?:\\\\[A-Za-z_]\w*)*(?![\w\\\\-]|\s*:(?!:)|\s*\()/',
            static function (array $match) use ($namespace, $imports): string {
                $name = $match[0];
                if ($name[0] === "'" || $name[0] === '"' || $name[0] === '\\' || in_array(strtolower($name), Shape::KEYWORDS, true)) {
                    return $name;
                }
                $first = explode('\\', $name)[0];
                if (isset($imports[strtolower($first)])) {
                    return '\\' . $imports[strtolower($first)] . substr($name, strlen($first));
                }

                return '\\' . ($namespace === '' ? '' : $namespace . '\\') . $name;
            },
            $type,
        );
    }

    /** @return array{string, array<string, string>} the file's namespace and its class imports */
    private static function context(string $file): array
    {
        $source = @file_get_contents($file);
        if ($source === false) {
            return ['', []];
        }
        $tokens    = PhpToken::tokenize($source);
        $namespace = '';
        $imports   = [];
        $depth     = 0;
        foreach ($tokens as $at => $token) {
            if ($token->id === ord('{') || $token->is([T_CURLY_OPEN, T_DOLLAR_OPEN_CURLY_BRACES])) {
                $depth++;
            } elseif ($token->id === ord('}')) {
                $depth--;
            } elseif ($token->is(T_NAMESPACE)) {
                $next      = self::significant($tokens, $at + 1);
                $namespace = $next !== null && $tokens[$next]->is([T_STRING, T_NAME_QUALIFIED]) ? $tokens[$next]->text : $namespace;
            } elseif ($token->is(T_USE) && $depth === 0) {
                // Only a top-level use imports; one inside a class body is a trait.
                $next = self::significant($tokens, $at + 1);
                if ($next === null || $tokens[$next]->is([T_FUNCTION, T_CONST])) {
                    continue;
                }
                $statement = '';
                for ($j = $next; $j < count($tokens) && $tokens[$j]->id !== ord(';'); $j++) {
                    $statement .= $tokens[$j]->text;
                }
                $imports = [...$imports, ...self::imports($statement)];
            }
        }

        return [$namespace, $imports];
    }

    /** @return array<string, string> lowercased alias => class */
    private static function imports(string $statement): array
    {
        $statement = (string) preg_replace('/\s+/', ' ', $statement);
        $prefix    = '';
        if (str_contains($statement, '{')) {
            $prefix    = ltrim(trim(substr($statement, 0, (int) strpos($statement, '{'))), '\\');
            $statement = substr($statement, (int) strpos($statement, '{') + 1, -1);
        }
        $imports = [];
        foreach (explode(',', $statement) as $clause) {
            $clause = trim($clause);
            if ($clause === '' || preg_match('/^(function|const)\s/i', $clause) === 1) {
                continue;
            }
            $parts = preg_split('/\s+as\s+/i', $clause) ?: [$clause];
            $name  = ltrim($prefix . trim($parts[0]), '\\');
            $last  = strrpos($name, '\\');
            $alias = trim($parts[1] ?? ($last === false ? $name : substr($name, $last + 1)));
            if ($name !== '' && $alias !== '') {
                $imports[strtolower($alias)] = $name;
            }
        }

        return $imports;
    }

    /** @param list<PhpToken> $tokens */
    private static function significant(array $tokens, int $from): ?int
    {
        for ($count = count($tokens); $from < $count; $from++) {
            if (!$tokens[$from]->isIgnorable()) {
                return $from;
            }
        }

        return null;
    }
}
