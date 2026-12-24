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
    /**
     * @param ?array<string, mixed> $selection tag/ref/group criteria from the CLI
     * @param bool                  $listOnly  emit the selected tests as JSON lines and run none
     * @param ?int                  $line      run only the test declared at or above this Markdown line
     */
    public function __construct(
        private readonly Events $events,
        private readonly string $root,
        private readonly ?Filter $filter = null,
        private readonly ?Coverage $coverage = null,
        private readonly ?array $selection = null,
        private readonly bool $listOnly = false,
        private readonly ?int $line = null,
        private readonly ?string $headingGroup = null,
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
            $meta   = [];
            foreach ($inline ? [] : $this->scopes($path) as $scope) {
                $scopes[$scope] = $this->load($scope);
                if (str_ends_with($scope, '.md')) {
                    $scopeText = @file_get_contents($scope);
                    if ($scopeText !== false) {
                        $meta = Context::merge($meta, Markdown::frontmatter($scopeText));
                    }
                }
            }
            $markdown = '';
            $cells    = [];
            if ($inline) {
                $groups = [['anchor' => '', 'registry' => Inline::registry($path), 'error' => null]];
                $baseMeta = $meta;
            } else {
                $markdown = @file_get_contents($path);
                if ($markdown === false) {
                    throw new LogicException("cannot read {$path}");
                }
                $baseMeta = Context::merge($meta, Markdown::frontmatter($markdown));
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
            $frontCells = $baseMeta['cells'] ?? [];
            if ($frontCells !== null && !is_array($frontCells)) {
                throw new LogicException('frontmatter `cells` is no mapping');
            }
            foreach ($groups as &$group) {
                $override = $frontCells[$group['anchor']] ?? null;
                if ($override !== null && !is_array($override)) {
                    throw new LogicException("frontmatter `cells.{$group['anchor']}` is no mapping");
                }
                $groupMeta = $override === null ? $baseMeta : Context::merge($baseMeta, $override);
                $group['context'] = Context::values($groupMeta);
                if ($group['error'] === null) {
                    self::applyFrontmatter($group['registry'], $groupMeta);
                }
            }
            unset($group);
        } catch (Throwable $e) {
            fwrite(STDERR, "crucible runner: {$file} did not load: " . self::describe($e) . "\n");

            return 2;
        }
        $multi = count($cells) > 1;
        $chosenLine = $this->chosenLine($groups);
        if ($this->line !== null && $chosenLine === null) {
            fwrite(STDERR, "crucible runner: line {$this->line} is above the first test in {$file}\n");

            return 2;
        }
        if ($this->listOnly) {
            return $this->listFile($file, $groups, $multi, $chosenLine);
        }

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
        $stopOnFailure = getenv('CRUCIBLE_STOP_ON_FAILURE') === '1';
        $stopAfterFailure = false;
        $steps   = $inline ? [] : Markdown::steps($markdown);
        $unitOf  = $this->headingGroup === null || $inline ? null : Markdown::unitsByLine($markdown);
        if ($unitOf !== null && !in_array($this->headingGroup, $unitOf, true)) {
            fwrite(STDERR, "crucible runner: no heading group `{$this->headingGroup}` in {$file}\n");

            return 2;
        }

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
            Context::set($group['context'] ?? []);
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
            if ($stopAfterFailure) {
                break;
            }
            $context = $group['context'] ?? [];
            Context::set($context);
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
                if ($stopAfterFailure) {
                    break;
                }
                // Another group's tests are that group's to run, so they are not counted here.
                if ($unitOf !== null && $group['error'] === null && ($unitOf[$call->line ?? 0] ?? 'prologue') !== $this->headingGroup) {
                    continue;
                }
                $selected = ($this->line === null || $call->line === $chosenLine)
                    && $this->selectionMatches($context, $call->groups);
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
                    if (
                        !$selected
                        || ($this->filter !== null && !$this->filter->matches($id))
                        || !$this->inShard($id)
                    ) {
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
                    if ($stopOnFailure && in_array($outcome, ['fail', 'error', 'risky'], true)) {
                        $stopAfterFailure = true;
                        break;
                    }
                }
                if (!$ran) {
                    continue;
                }
                $done[$call->id()] = ['passed' => $passed, 'value' => $value, 'rows' => array_key_first($rows) !== ''];
                if ($step !== null) {
                    $stepPassed[$step] = ($stepPassed[$step] ?? true) && $passed;
                }
                if ($stopAfterFailure) {
                    break;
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
                Context::set($group['context'] ?? []);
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
                if ($this->headingGroup !== null && $matches !== []) {
                    throw new LogicException("{$call->name} depends on `{$name}`, which is not in heading group `{$this->headingGroup}`: a dependency must sit in the same H2 group");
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

    private function inShard(string $id): bool
    {
        $shard = getenv('CRUCIBLE_SHARD');
        if ($shard === false || $shard === '') {
            return true;
        }
        if (!preg_match('/^([1-9]\d*)\/([1-9]\d*)$/', $shard, $match)) {
            throw new LogicException('invalid CRUCIBLE_SHARD');
        }
        $part = (int) $match[1] - 1;
        $of   = (int) $match[2];
        if ($part >= $of) {
            throw new LogicException('invalid CRUCIBLE_SHARD');
        }
        $hash = 0x811c9dc5;
        foreach (str_split($id) as $byte) {
            $hash = (($hash ^ ord($byte)) * 0x01000193) & 0xffffffff;
        }

        return ($hash % $of) === $part;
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
        $repeat = max(1, (int) (getenv('CRUCIBLE_REPEAT') ?: '1'));
        $retries = max(0, (int) (getenv('CRUCIBLE_RETRIES') ?: '0'));
        $started = hrtime(true);
        $output = '';
        $assertions = 0;
        $outcome = 'pass';
        $message = null;
        $value = null;
        $flaky = false;

        for ($iteration = 0; $iteration < $repeat; $iteration++) {
            $iterationOutcome = 'pass';
            for ($attempt = 0; $attempt <= $retries; $attempt++) {
                [$attemptOutcome, $attemptMessage, $attemptValue, $attemptAssertions, $attemptOutput] = $this->attempt(
                    $id,
                    $call,
                    $args,
                    $unmet,
                    $case,
                    $caseErr,
                    $hooks,
                    $snapshotTest,
                );
                $output .= $attemptOutput;
                $assertions += $attemptAssertions;
                if ($attemptOutcome === 'pass') {
                    if ($attempt > 0) {
                        $flaky = true;
                    }
                    $value = $attemptValue;
                    $iterationOutcome = 'pass';
                    if ($outcome === 'pass') {
                        $message = null;
                    }
                    break;
                }
                $iterationOutcome = $attemptOutcome;
                $message = $attemptMessage;
                if (in_array($attemptOutcome, ['skip', 'incomplete'], true)) {
                    break;
                }
            }
            if ($iterationOutcome !== 'pass') {
                $outcome = $iterationOutcome;
            }
        }

        Assertions::$count = $assertions;
        if ($output !== '') {
            $this->events->emit('test:output', ['id' => $id, 'output' => $output]);
        }
        $finish = [
            'id'         => $id,
            'outcome'    => $outcome,
            'duration'   => (hrtime(true) - $started) / 1e9,
            'assertions' => $assertions,
            'flaky'      => $flaky,
        ];
        if ($message !== null && $message !== '') {
            $finish['message'] = $message;
        }
        $this->events->emit('test:finish', $finish);

        return [$outcome, $value];
    }

    /**
     * Runs one test attempt without reporting its own test events.
     *
     * @param list<mixed>|Throwable                                                     $args
     * @param ?string                                                                   $unmet
     * @param list<array{when: 'before'|'after', describe: list<string>, body: Closure}> $hooks
     *
     * @return array{string, ?string, mixed, int, string}
     */
    private function attempt(string $id, TestCall $call, array|Throwable $args, ?string $unmet, string $case, ?Throwable $caseErr, array $hooks, ?string $snapshotTest): array
    {
        Snapshot::test($snapshotTest ?? $call->id());
        Assertions::$count = 0;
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

        return [$outcome, $message, $value, Assertions::$count, $output];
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
            $args = self::resolveContext($body, $args, Context::get());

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

    /**
     * The test line a `path:line` selection asks for: the last test declared
     * at or above the given Markdown line, or null when none is.
     *
     * @param list<array<string, mixed>> $groups
     */
    private function chosenLine(array $groups): ?int
    {
        if ($this->line === null) {
            return null;
        }
        $chosen = null;
        foreach ($groups as $group) {
            if ($group['error'] !== null) {
                continue;
            }
            foreach ($group['registry']->tests as $call) {
                if ($call->line !== null && $call->line <= $this->line && ($chosen === null || $call->line > $chosen)) {
                    $chosen = $call->line;
                }
            }
        }

        return $chosen;
    }

    /**
     * Emit the tests a run would select as JSON lines, one per dataset row,
     * without executing any test body or hook.
     *
     * @param list<array<string, mixed>> $groups
     */
    private function listFile(string $file, array $groups, bool $multi, ?int $chosenLine): int
    {
        foreach ($groups as $group) {
            if ($group['error'] !== null) {
                continue;
            }
            $context = $group['context'] ?? [];
            Context::set($context);
            $anchor = $group['anchor'];
            $prefix = $file . ($multi ? '#' . $anchor : '') . '::';
            foreach ($group['registry']->tests as $call) {
                if (($this->line !== null && $call->line !== $chosenLine)
                    || !$this->selectionMatches($context, $call->groups)) {
                    continue;
                }
                try {
                    $rows = $this->rows($call, $group['registry']);
                } catch (Throwable) {
                    $rows = ['' => []];
                }
                foreach (array_keys($rows) as $key) {
                    $key = (string) $key;
                    $id = $prefix . $call->id() . ($key === '' ? '' : '#' . $key);
                    if ($this->filter !== null && !$this->filter->matches($id)) {
                        continue;
                    }
                    $tags = $context['tags'] ?? [];
                    $refs = $context['refs'] ?? [];
                    $entry = [
                        'id'       => $id,
                        'file'     => $file,
                        'name'     => $call->id(),
                        'anchor'   => $multi ? $anchor : null,
                        'dataset'  => $key === '' ? null : $key,
                        'line'     => $call->line,
                        'groups'   => $call->groups,
                        'tags'     => is_array($tags) ? array_values($tags) : [$tags],
                        'refs'     => is_array($refs) ? (object) $refs : (object) [],
                        'skipped'  => $call->skip,
                    ];
                    fwrite(STDOUT, json_encode($entry, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES) . "\n");
                }
            }
        }

        return 0;
    }

    /**
     * Whether a test matches the CLI's frontmatter criteria: tags (any),
     * refs key=value (any), groups (any); exclusions of each always win.
     * Criteria of different kinds AND together.
     *
     * @param array<string, mixed> $context
     * @param list<string>         $groups
     */
    private function selectionMatches(array $context, array $groups): bool
    {
        if ($this->selection === null) {
            return true;
        }
        $list = static fn (mixed $value): array => is_array($value) ? array_values(array_filter($value, is_string(...))) : (is_string($value) ? [$value] : []);
        $tags = $list($context['tags'] ?? []);
        $refs = is_array($context['refs'] ?? null) ? $context['refs'] : [];
        $criteria = [
            ['include' => $this->selection['groups'] ?? null, 'exclude' => $this->selection['exclude_groups'] ?? null, 'have' => $groups],
        ];
        $matched = static function (array $needles, array $have): bool {
            foreach ($needles as $needle) {
                if (in_array($needle, $have, true)) {
                    return true;
                }
            }

            return false;
        };
        foreach ($criteria as $rule) {
            $include = is_array($rule['include']) ? $rule['include'] : [];
            $exclude = is_array($rule['exclude']) ? $rule['exclude'] : [];
            if ($include !== [] && !$matched($include, $rule['have'])) {
                return false;
            }
            if ($exclude !== [] && $matched($exclude, $rule['have'])) {
                return false;
            }
        }
        $tagInclude = is_array($this->selection['tags'] ?? null) ? $this->selection['tags'] : [];
        $tagExclude = is_array($this->selection['exclude_tags'] ?? null) ? $this->selection['exclude_tags'] : [];
        if ($tagInclude !== [] && !$matched($tagInclude, $tags)) {
            return false;
        }
        if ($tagExclude !== [] && $matched($tagExclude, $tags)) {
            return false;
        }
        $checkRefs = static function (array $rules, array $refs, bool $include): ?bool {
            if ($rules === []) {
                return null;
            }
            foreach ($rules as $rule) {
                if (!is_string($rule) || !str_contains($rule, '=')) {
                    continue;
                }
                [$key, $value] = explode('=', $rule, 2);
                $hit = array_key_exists($key, $refs) && (string) $refs[$key] === $value;
                if ($include && $hit) {
                    return true;
                }
                if (!$include && $hit) {
                    return false;
                }
            }

            return $include ? false : null;
        };
        $refInclude = is_array($this->selection['refs'] ?? null) ? $this->selection['refs'] : [];
        $refExclude = is_array($this->selection['exclude_refs'] ?? null) ? $this->selection['exclude_refs'] : [];
        if ($checkRefs($refInclude, $refs, true) === false) {
            return false;
        }
        if ($checkRefs($refExclude, $refs, false) === false) {
            return false;
        }

        return true;
    }

    /**
     * Fill closure parameters not supplied by datasets/depends from the
     * merged frontmatter context by parameter name, so a test may declare
     * `function (string $source)` and receive frontmatter `source`.
     *
     * @param list<mixed>|array<int|string, mixed> $args
     * @param array<string, mixed>                 $context
     *
     * @return array<int|string, mixed>
     */
    private static function resolveContext(Closure $body, array $args, array $context): array
    {
        if ($context === []) {
            return $args;
        }
        $params   = (new ReflectionFunction($body))->getParameters();
        $provided = count(array_filter(array_keys($args), is_int(...)));
        $named    = [];
        foreach ($params as $i => $param) {
            if ($i < $provided || $param->isVariadic()) {
                continue;
            }
            $name = $param->getName();
            if (array_key_exists($name, $context) && !array_key_exists($name, $args)) {
                $named[$name] = $context[$name];
            }
        }

        return $named === [] ? $args : [...$args, ...$named];
    }

    /**
     * Apply runner-level frontmatter declarations to a document/cell: uses
     * (test case classes/traits), datasets, groups, skip, alone. Unknown keys
     * stay available through meta().
     *
     * @param array<string, mixed> $meta
     */
    private static function applyFrontmatter(Registry $registry, array $meta): void
    {
        if (array_key_exists('uses', $meta)) {
            if (!is_array($meta['uses']) || !array_is_list($meta['uses'])) {
                throw new LogicException('frontmatter `uses` is no list of classes or traits');
            }
            foreach ($meta['uses'] as $class) {
                if (!is_string($class) || $class === '') {
                    throw new LogicException('frontmatter `uses` names no class or trait');
                }
            }
            if ($meta['uses'] !== []) {
                $registry->uses[] = new UsesCall(array_values($meta['uses']));
            }
        }
        if (array_key_exists('datasets', $meta)) {
            if (!is_array($meta['datasets'])) {
                throw new LogicException('frontmatter `datasets` is no mapping of names to rows');
            }
            foreach ($meta['datasets'] as $name => $rows) {
                if (!is_string($name) || $name === '' || !is_array($rows)) {
                    throw new LogicException('frontmatter `datasets` must map names to lists of rows');
                }
                $registry->datasets[$name] = $rows;
            }
        }
        $groups = [];
        if (array_key_exists('group', $meta)) {
            $list = is_string($meta['group']) ? [$meta['group']] : $meta['group'];
            if (!is_array($list) || !array_is_list($list)) {
                throw new LogicException('frontmatter `group` is no list of names');
            }
            foreach ($list as $group) {
                if (!is_string($group) || $group === '') {
                    throw new LogicException('frontmatter `group` names no group');
                }
                $groups[] = $group;
            }
            if ($groups !== []) {
                foreach ($registry->tests as $call) {
                    $call->group(...$groups);
                }
            }
        }
        $skip = $meta['skip'] ?? null;
        if ($skip !== null && $skip !== false) {
            if (!is_bool($skip) && !is_string($skip)) {
                throw new LogicException('frontmatter `skip` is neither true/false nor a reason');
            }
            $reason = is_string($skip) ? $skip : 'skipped by frontmatter';
            foreach ($registry->tests as $call) {
                $call->skip ??= $reason;
            }
        }
        if (($meta['alone'] ?? false) === true) {
            $registry->alone = true;
        } elseif (array_key_exists('alone', $meta) && $meta['alone'] !== false) {
            throw new LogicException('frontmatter `alone` is neither true nor false');
        }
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
