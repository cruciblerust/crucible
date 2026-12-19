<?php

declare(strict_types=1);

namespace Crucible2\Runner;

use Closure;
use Error;
use LogicException;
use ReflectionClass;
use ReflectionFunction;
use ReflectionNamedType;
use Throwable;

/**
 * Runs one .crucible.md file: reads the scope files above it, then the file,
 * then each test the file declared, one dataset row at a time, and reports
 * every outcome as an event.
 *
 * A test's id is `<file>::<describe > ... > name>`, and `#<key>` after it for
 * a dataset row: the row's key, or its index when the dataset has no keys.
 */
final class Runner
{
    private const string SCOPE = 'crucible.md';

    private const string BASE = TestCase::class;

    /**
     * @param ?Filter   $filter   the tests to run; the others are left out, counted and not reported
     * @param ?Coverage $coverage the lines each test runs, when the run asked for them
     */
    public function __construct(
        private readonly Events $events,
        private readonly string $root,
        private readonly ?Filter $filter = null,
        private readonly ?Coverage $coverage = null,
    ) {}

    /**
     * A `.php` file is the project's source, read for the tests written inside it (Inline):
     * no scope file reaches it and it has no steps. A Markdown document may hold several test
     * files (D-211): each cell compiles on its own, while functions and classes are shared in
     * document order, and every test still gets its own uses() instance and hooks.
     *
     * @return int 0 when every test reported, 2 when the file could not be read or loaded
     */
    public function file(string $file): int
    {
        $path   = $this->root . '/' . $file;
        $inline = str_ends_with($file, '.php');
        try {
            $scopes = [];
            foreach ($inline ? [] : $this->scopes($path) as $scope) {
                $scopes[$scope] = $this->load($scope);
            }
            $markdown = '';
            $cells    = [];
            if ($inline) {
                $groups = [['anchor' => '', 'registry' => Inline::registry($path), 'error' => null]];
            } else {
                $markdown = @file_get_contents($path);
                if ($markdown === false) {
                    throw new LogicException("cannot read {$path}");
                }
                $cells = Markdown::cells($markdown);
                $multi = count($cells) > 1;
                $groups = [];
                if ($cells === []) {
                    $groups[] = ['anchor' => '', 'registry' => new Registry(), 'error' => null];
                } else {
                    foreach ($cells as $cell) {
                        try {
                            $code     = substr(Markdown::located(Markdown::compileCell($markdown, $cell), $path), strlen('<?php'));
                            $registry = new Registry();
                            $registry->reading(static function () use ($code): void {
                                eval($code);
                            });
                            $groups[] = ['anchor' => $cell['anchor'], 'registry' => $registry, 'error' => null];
                        } catch (Throwable $e) {
                            if (!$multi) {
                                throw $e;
                            }
                            $groups[] = ['anchor' => $cell['anchor'], 'registry' => new Registry(), 'error' => $e];
                        }
                    }
                }
            }
        } catch (Throwable $e) {
            fwrite(STDERR, "crucible runner: {$file} did not load: " . self::describe($e) . "\n");

            return 2;
        }
        $multi = count($cells) > 1;

        // A file (or any of its cells) that runs alone says so and waits for
        // crucible's answer, sent once no other file runs.
        foreach ($groups as $group) {
            if ($group['error'] === null && $group['registry']->alone) {
                Binary::ask('suite:alone', ['file' => $file]);
                break;
            }
        }

        Snapshot::begin($path);
        $this->events->emit('suite:start', ['file' => $file]);
        $counts  = [];
        $leftOut = 0;
        $steps   = $inline ? [] : Markdown::steps($markdown);

        // Each cell's case class, from its own uses() and the scopes above it.
        foreach ($groups as &$group) {
            $group['caseErr'] = null;
            $group['hookErr'] = null;
            if ($group['error'] !== null) {
                $group['case'] = self::BASE;
                continue;
            }
            try {
                $group['case'] = $this->caseClass($path, $group['registry'], $scopes);
            } catch (Throwable $e) {
                $group['case']    = self::BASE;
                $group['caseErr'] = $e;
            }
        }
        unset($group);

        // setUpBeforeClass runs once per case class the document uses.
        $setUp = [];
        foreach ($groups as $group) {
            if ($group['error'] !== null || $group['caseErr'] !== null) {
                continue;
            }
            $case = $group['case'];
            if (array_key_exists($case, $setUp)) {
                continue;
            }
            try {
                if (method_exists($case, 'setUpBeforeClass')) {
                    $case::setUpBeforeClass();
                }
                $setUp[$case] = null;
            } catch (Throwable $e) {
                $setUp[$case] = $e;
                foreach ($groups as &$other) {
                    if ($other['error'] === null && $other['case'] === $case) {
                        $other['caseErr'] = $e;
                        $other['case']    = self::BASE;
                    }
                }
                unset($other);
            }
        }

        // The document's beforeAll hooks run at the start of its group, in
        // document order, once per cell that has its own.
        foreach ($groups as &$group) {
            if ($group['error'] !== null || $group['caseErr'] !== null) {
                continue;
            }
            foreach ($group['registry']->fileHooks['first'] as $hook) {
                try {
                    self::fileHook($hook, $group['case'])();
                } catch (Throwable $e) {
                    $group['hookErr'] = $e;
                    break;
                }
            }
        }
        unset($group);

        // Names declared across the document, so a depends() that crosses a
        // test file boundary or names a duplicate is refused by name (D-213).
        $allNames = [];
        foreach ($groups as $group) {
            foreach ($group['registry']->tests as $declared) {
                $entry = ['anchor' => $group['anchor'], 'id' => $declared->id()];
                $allNames[$declared->id()][] = $entry;
                if ($declared->name !== $declared->id()) {
                    $allNames[$declared->name][] = $entry;
                }
            }
        }
        foreach ($allNames as $key => &$entries) {
            $unique = [];
            foreach ($entries as $entry) {
                $unique[$entry['anchor'] . "\0" . $entry['id']] = $entry;
            }
            $entries = array_values($unique);
        }
        unset($entries);

        foreach ($groups as $group) {
            $anchor  = $group['anchor'];
            $prefix  = $file . ($multi ? '#' . $anchor : '') . '::';
            $own     = $group['registry'];
            $case    = $group['case'];
            $caseErr = $group['hookErr'] ?? $group['caseErr'];
            $calls   = $own->tests;
            if ($group['error'] !== null) {
                $error   = $group['error'];
                $calls   = [new TestCall('compile error', static function () use ($error): void {
                    throw $error;
                }, [])];
                $case    = self::BASE;
                $caseErr = null;
            }
            /** @var array<string, array{passed: bool, value: mixed, rows: bool}> $done each test that ran, by its id in the cell */
            $done       = [];
            /** @var list<string> $order */
            $order      = [];
            /** @var array<string, bool> $stepPassed */
            $stepPassed = [];

            foreach ($calls as $call) {
                $after = [];
                try {
                    $rows  = $this->rows($call, $own);
                    $after = $this->after($call, $done, $allNames, $anchor);
                } catch (Throwable $e) {
                    $rows = ['' => $e];
                }
                // A test under a Step heading runs once every test of the step above passed.
                $step    = $call->line === null ? null : ($steps[$call->line] ?? null);
                $stopped = null;
                if ($step !== null) {
                    if (!in_array($step, $order, true)) {
                        $order[] = $step;
                    }
                    $above = $order[(int) array_search($step, $order, true) - 1] ?? null;
                    // A step the filter left out whole stops nothing.
                    if ($above !== null && !($stepPassed[$above] ?? true)) {
                        $stopped = "the step above, `{$above}`, did not pass";
                    }
                }
                $unmet = is_string($after) ? $after : $stopped;

                $passed = true;
                $value  = null;
                $ran    = false;
                foreach ($rows as $key => $args) {
                    $id = $prefix . $call->id() . ($key === '' ? '' : '#' . $key);
                    if ($this->filter !== null && !$this->filter->matches($id)) {
                        $leftOut++;
                        continue;
                    }
                    $ran = true;
                    if (is_array($args) && is_array($after)) {
                        $args = [...$args, ...$after];
                    }
                    $snapshotTest = $multi ? $anchor . '::' . $call->id() : $call->id();
                    [$outcome, $value] = $this->test($id, $call, $args, $unmet, $case, $caseErr, $own->hooks, $snapshotTest);
                    $counts[$outcome] = ($counts[$outcome] ?? 0) + 1;
                    $passed = $passed && $outcome === 'pass';
                }
                if (!$ran) {
                    continue;
                }
                $done[$call->id()] = ['passed' => $passed, 'value' => $value, 'rows' => array_key_first($rows) !== ''];
                if ($step !== null) {
                    $stepPassed[$step] = ($stepPassed[$step] ?? true) && $passed;
                }
            }
        }

        Snapshot::finish();
        $this->events->emit('suite:finish', ['file' => $file, 'counts' => $counts === [] ? (object) [] : $counts, 'left_out' => $leftOut]);

        // After the last test no test is left to carry an error, so a teardown
        // that throws breaks the file. afterAll hooks run in document order,
        // then tearDownAfterClass for each case whose setup succeeded.
        foreach ($groups as $group) {
            if ($group['error'] !== null || $group['caseErr'] !== null || $group['hookErr'] !== null) {
                continue;
            }
            try {
                foreach ($group['registry']->fileHooks['last'] as $hook) {
                    self::fileHook($hook, $group['case'])();
                }
            } catch (Throwable $e) {
                fwrite(STDERR, "crucible runner: {$file}: afterAll: " . self::describe($e) . "\n");

                return 2;
            }
        }
        foreach ($setUp as $case => $error) {
            if ($error !== null) {
                continue;
            }
            try {
                if (method_exists($case, 'tearDownAfterClass')) {
                    $case::tearDownAfterClass();
                }
            } catch (Throwable $e) {
                fwrite(STDERR, "crucible runner: {$file}: tearDownAfterClass: " . self::describe($e) . "\n");

                return 2;
            }
        }

        return 0;
    }

    /**
     * What the tests a test depends on returned, in the order it names them, or why it does
     * not run: one did not pass. A name is looked for inside the test's own describe() block
     * first, then in the whole file, among the tests that ran before it.
     *
     * @param array<string, array{passed: bool, value: mixed, rows: bool}> $done
     *
     * @return list<mixed>|string
     */
    private function after(TestCall $call, array $done, array $allNames = [], string $anchor = ''): array|string
    {
        $values = [];
        foreach ($call->depends as $name) {
            $id = null;
            foreach ([implode(' > ', [...$call->describe, $name]), $name] as $candidate) {
                if (array_key_exists($candidate, $done)) {
                    $id = $candidate;
                    break;
                }
            }
            if ($id === null) {
                $matches = [];
                foreach ([implode(' > ', [...$call->describe, $name]), $name] as $candidate) {
                    foreach ($allNames[$candidate] ?? [] as $entry) {
                        $matches[$entry['anchor'] . "\0" . $entry['id']] = $entry;
                    }
                }
                $matches = array_values($matches);
                if (count($matches) > 1) {
                    throw new LogicException("{$call->name} depends on `{$name}`, which is declared more than once in the document");
                }
                if ($matches !== [] && $matches[0]['anchor'] !== $anchor) {
                    throw new LogicException("{$call->name} depends on `{$name}`, which is declared in another test file");
                }
                if ($this->filter !== null) {
                    return "it depends on `{$name}`, which the filter left out";
                }
                throw new LogicException("{$call->name} depends on `{$name}`, and no test above it has that name");
            }
            if ($done[$id]['rows']) {
                throw new LogicException("{$call->name} depends on `{$name}`, which runs once per dataset row: a step waits on one value");
            }
            if (!$done[$id]['passed']) {
                return "it depends on `{$name}`, which did not pass";
            }
            $values[] = $done[$id]['value'];
        }

        return $values;
    }

    /** A file hook, in the case class's scope and with no test case, since none exists outside a test. */
    private static function fileHook(Closure $hook, string $case): Closure
    {
        return Closure::bind($hook, null, $case);
    }

    /**
     * Runs one test, or one dataset row of it, reports it, and returns its outcome and what
     * its body returned.
     *
     * @param list<mixed>|Throwable                                                     $args  the row's arguments, then what the tests it depends on returned, or why they could not be read
     * @param ?string                                                                   $unmet why a test it depends on stops it
     * @param list<array{when: 'before'|'after', describe: list<string>, body: Closure}> $hooks
     *
     * @return array{string, mixed}
     */
    private function test(string $id, TestCall $call, array|Throwable $args, ?string $unmet, string $case, ?Throwable $caseErr, array $hooks, ?string $snapshotTest = null): array
    {
        $this->events->emit('test:start', ['id' => $id]);
        Snapshot::test($snapshotTest ?? $call->id());
        Assertions::$count = 0;
        $started = hrtime(true);
        $level   = ob_get_level();
        ob_start();
        $message = null;
        $value   = null;

        try {
            $outcome = match (true) {
                $call->skip !== null   => 'skip',
                $call->body === null   => 'skip',
                $unmet !== null        => 'skip',
                default                => null,
            };
            $message = $call->skip ?? ($call->body === null ? 'no body yet' : $unmet);
            if ($outcome === null) {
                if ($caseErr !== null) {
                    throw $caseErr;
                }
                if ($args instanceof Throwable) {
                    throw $args;
                }
                $this->coverage?->start();
                try {
                    [$outcome, $message, $value] = $this->body($call, $args, $case, $hooks);
                } finally {
                    $this->coverage?->stop($id);
                }
            }
        } catch (Throwable $e) {
            [$outcome, $message] = self::judge($e);
        }

        $output = '';
        while (ob_get_level() > $level) {
            $output = (string) ob_get_clean() . $output;
        }
        if ($output !== '') {
            $this->events->emit('test:output', ['id' => $id, 'output' => $output]);
        }

        $finish = [
            'id'         => $id,
            'outcome'    => $outcome,
            'duration'   => (hrtime(true) - $started) / 1e9,
            'assertions' => Assertions::$count,
        ];
        if ($message !== null && $message !== '') {
            $finish['message'] = $message;
        }
        $this->events->emit('test:finish', $finish);

        return [$outcome, $value];
    }

    /**
     * The test case, its hooks and the body, in that order; tearDown and the
     * after hooks run whatever the body did. A test is risky when nothing was
     * asserted by the time its teardown is done: Laravel counts a Mockery
     * expectation in its own tearDown.
     *
     * @param list<mixed>                                                               $args
     * @param list<array{when: 'before'|'after', describe: list<string>, body: Closure}> $hooks
     *
     * @return array{string, ?string, mixed} the outcome, its message and what the body returned
     */
    private function body(TestCall $call, array $args, string $case, array $hooks): array
    {
        $object = self::instantiate($case, $call->name);
        $mine   = array_filter($hooks, static fn (array $hook): bool => array_slice($call->describe, 0, count($hook['describe'])) === $hook['describe']);

        $result        = null;
        $value         = null;
        Running::$test = $object;
        try {
            if (method_exists($object, 'setUp')) {
                (fn () => $this->setUp())->call($object);
            }
            foreach ($mine as $hook) {
                if ($hook['when'] === 'before') {
                    self::bind($hook['body'], $object)();
                }
            }

            $body = self::bind($call->body, $object);
            $args = self::resolveClosures($body, $args, $object);

            if ($call->throws === null) {
                $value  = $body(...$args);
                $result = ['pass', null];
            } else {
                [$class, $part] = $call->throws;
                try {
                    $body(...$args);
                    $result = ['fail', "Expected {$class}" . ($part === null ? '' : ' with ' . Export::value($part)) . ' to be thrown.'];
                } catch (Throwable $thrown) {
                    if (!$thrown instanceof $class) {
                        throw $thrown;
                    }
                    Assertions::$count++;
                    $result = $part === null || str_contains($thrown->getMessage(), $part)
                        ? ['pass', null]
                        : ['fail', 'Expected a message containing ' . Export::value($part) . ', it said ' . Export::value($thrown->getMessage()) . '.'];
                }
            }
        } catch (Throwable $e) {
            $result = self::judge($e);
        } finally {
            try {
                // The pages close first, while the application that answers them still stands.
                if (Browser\Browsing::$handler !== null) {
                    $why = Browser\Browsing::end($call->name, $result !== null && $result[0] === 'pass');
                    if ($why !== null && $result !== null) {
                        $result[1] = ($result[1] ?? '') . "\n" . $why;
                    }
                }
                foreach ($mine as $hook) {
                    if ($hook['when'] === 'after') {
                        self::bind($hook['body'], $object)();
                    }
                }
                if (method_exists($object, 'tearDown')) {
                    (fn () => $this->tearDown())->call($object);
                }
                if (method_exists($object, 'verifyTestDoubles')) {
                    $object->verifyTestDoubles();
                }
            } catch (Throwable $e) {
                // A failing teardown is the test's outcome when the body passed.
                if ($result === null || $result[0] === 'pass') {
                    $result = self::judge($e);
                }
            } finally {
                Running::$test = null;
            }
        }

        if ($result[0] === 'pass' && Assertions::$count === 0) {
            $result = ['risky', 'the test made no assertion'];
        }

        return [...$result, $value];
    }

    /**
     * The dataset rows a test runs with, keyed as its id shows them: `''` for
     * a test without datasets, and for several ->with() every combination,
     * the keys joined by `#`.
     *
     * @return array<string, list<mixed>>
     */
    private function rows(TestCall $call, Registry $own): array
    {
        $rows = ['' => []];
        foreach ($call->datasets as $dataset) {
            if (is_string($dataset)) {
                $dataset = $own->datasets[$dataset] ?? throw new LogicException("no dataset named `{$dataset}`");
            }
            if ($dataset instanceof Closure) {
                $dataset = $dataset();
            }
            $next = [];
            foreach ($rows as $prefix => $before) {
                foreach ($dataset as $key => $row) {
                    $row = is_array($row) ? $row : [$row];
                    $next[$prefix === '' ? (string) $key : $prefix . '#' . $key] = [...$before, ...$row];
                }
            }
            $rows = $next;
        }

        return $rows;
    }

    /**
     * A dataset value that is a closure is called, bound to the test case,
     * unless the parameter it fills asks for a closure or a callable.
     *
     * @param array<array-key, mixed> $args
     *
     * @return array<array-key, mixed>
     */
    private static function resolveClosures(Closure $body, array $args, object $case): array
    {
        $params = (new ReflectionFunction($body))->getParameters();
        $i = 0;
        foreach ($args as $key => $value) {
            $param = is_int($key) ? ($params[$i] ?? null) : null;
            $i++;
            if (!$value instanceof Closure) {
                continue;
            }
            $type = $param?->getType();
            if ($type instanceof ReflectionNamedType && in_array($type->getName(), ['Closure', 'callable', 'mixed'], true)) {
                continue;
            }
            $args[$key] = self::bind($value, $case)();
        }

        return $args;
    }

    /**
     * The class a test runs on: the class the file's own uses() names, else
     * the one a scope above it assigns, else crucible's own; with every trait
     * either names. A concrete class is made for the set, once per run.
     *
     * @param array<string, Registry> $scopes
     */
    private function caseClass(string $path, Registry $own, array $scopes): string
    {
        $base   = null;
        $traits = [];
        $take   = static function (UsesCall $uses, bool $mine) use (&$base, &$traits): void {
            foreach ($uses->classes as $name) {
                if (trait_exists($name)) {
                    $traits[] = $name;
                } elseif (class_exists($name)) {
                    if ($mine || $base === null) {
                        $base = $name;
                    }
                } else {
                    throw new Error("uses() names {$name}, which is no class or trait");
                }
            }
        };

        foreach ($scopes as $scope => $registry) {
            $dir = dirname($scope);
            foreach ($registry->uses as $uses) {
                $dirs = $uses->in === null ? [$dir] : array_map(static fn (string $in): string => $dir . '/' . trim($in, '/'), $uses->in);
                foreach ($dirs as $in) {
                    if (str_starts_with($path, $in . '/')) {
                        $take($uses, false);
                        break;
                    }
                }
            }
        }
        foreach ($own->uses as $uses) {
            $take($uses, true);
        }

        $base ??= self::BASE;
        $traits = array_values(array_unique($traits));
        if ($traits === [] && !(new ReflectionClass($base))->isAbstract()) {
            return $base;
        }

        $name = 'Crucible2Case_' . md5($base . '|' . implode('|', $traits));
        if (!class_exists($name, false)) {
            $use = $traits === [] ? '' : 'use \\' . implode(', \\', $traits) . ';';
            eval("#[\\AllowDynamicProperties] final class {$name} extends \\{$base} { {$use} }");
        }

        return $name;
    }

    /**
     * The scope files from the root down to the file's directory, outermost
     * first.
     *
     * @return list<string>
     */
    private function scopes(string $path): array
    {
        $found = [];
        $dir   = dirname($path);
        while (strlen($dir) >= strlen($this->root)) {
            if (is_file($dir . '/' . self::SCOPE)) {
                $found[] = $dir . '/' . self::SCOPE;
            }
            if ($dir === $this->root) {
                break;
            }
            $dir = dirname($dir);
        }

        return array_reverse($found);
    }

    /** Reads a Markdown file's code into a fresh registry. */
    private function load(string $path): Registry
    {
        $markdown = @file_get_contents($path);
        if ($markdown === false) {
            throw new LogicException("cannot read {$path}");
        }
        $code     = substr(Markdown::located(Markdown::toPhp($markdown), $path), strlen('<?php'));
        $registry = new Registry();
        $registry->reading(static function () use ($code): void {
            eval($code);
        });

        return $registry;
    }

    private static function instantiate(string $class, string $name): object
    {
        $reflection  = new ReflectionClass($class);
        $constructor = $reflection->getConstructor();

        return $constructor !== null && $constructor->getNumberOfRequiredParameters() > 0
            ? $reflection->newInstance($name)
            : $reflection->newInstance();
    }

    /** The closure with `$this` the test case, or only its class's scope when it is static. */
    private static function bind(Closure $closure, object $case): Closure
    {
        return (new ReflectionFunction($closure))->isStatic()
            ? Closure::bind($closure, null, $case::class)
            : Closure::bind($closure, $case, $case::class);
    }

    /** @return array{string, string} */
    private static function judge(Throwable $e): array
    {
        return match (true) {
            $e instanceof Skipped                       => ['skip', $e->getMessage()],
            $e instanceof AssertionFailed,
            $e instanceof PhpUnit\AssertionFailedError  => ['fail', $e->getMessage()],
            default                                     => ['error', self::describe($e)],
        };
    }

    private static function describe(Throwable $e): string
    {
        $where = str_contains($e->getFile(), "eval()'d code") ? 'line ' . $e->getLine() : $e->getFile() . ':' . $e->getLine();

        return $e::class . ': ' . $e->getMessage() . PhpUnit\Names::hint($e) . " ({$where})";
    }
}
