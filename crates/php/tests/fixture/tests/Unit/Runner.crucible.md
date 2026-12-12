# What the runner does with each kind of test

Every outcome the runner can give, one test each. `crates/php/tests/runner.rs`
holds the outcome each one must end as.

```php
declare(strict_types=1);

it('passes', function (): void {
    expect(1)->toBe(1)->not->toBe(2);
});

it('fails', function (): void {
    expect(1)->toBe(2);
});

it('errors', function (): void {
    throw new RuntimeException('broken');
});

it('asserts nothing', function (): void {});

it('is skipped')->skip('not now');

it('is skipped by a condition', function (): void {
    expect(true)->toBeFalse();
})->skip(true, 'not here');

it('skips itself', function (): void {
    $this->markTestSkipped('stopped');
});

it('throws as declared', function (): void {
    throw new RuntimeException('a part of it');
})->throws(RuntimeException::class, 'part');

it('fails when nothing is thrown', function (): void {
    expect(1)->toBe(1);
})->throws(RuntimeException::class);

test('names itself without it', function (): void {
    expect(true)->toBeTrue();
});
```

Datasets: a key names the row, and a dataset without keys numbers it.

```php
it('reads named rows', function (int $n, string $word): void {
    expect($word)->toBe($n === 1 ? 'a' : 'b');
})->with([
    'one' => [1, 'a'],
    'two' => [2, 'b'],
])->skip(false);

it('reads a list', function (int $n): void {
    expect($n)->toBeGreaterThan(2);
})->with([3, 4]);

it('calls a dataset closure', function (string $word): void {
    expect($word)->toBe('made');
})->with(static fn (): array => ['made' => ['made']]);
```

Hooks run on the test's own object, outermost first.

```php
beforeEach(function (): void {
    $this->steps = ['file'];
});

describe('outer', function (): void {
    beforeEach(function (): void {
        $this->steps[] = 'outer';
    });

    it('sees both hooks', function (): void {
        expect($this->steps)->toBe(['file', 'outer']);
    });
});

it('sees the file hook alone', function (): void {
    expect($this->steps)->toBe(['file']);
});
```

What the file is and what its scope gave it.

```php
it('knows its own folder', function (): void {
    expect(__DIR__)->toEndWith('/tests/Unit')
        ->and(__FILE__)->toEndWith('/tests/Unit/Runner.crucible.md');
});

it('takes the trait its scope names', function (): void {
    expect($this->greet())->toBe('hello');
});

it('prints', function (): void {
    echo 'said';
    expect('said')->toContain('ai');
});

it('throws through a matcher', function (): void {
    expect(fn () => throw new LogicException('no way'))->toThrow(LogicException::class, 'no');
    expect(fn () => throw new LogicException('no way'))->toThrow('way');
    expect(fn () => throw new LogicException('no way'))->toThrow(function (LogicException $e): void {
        expect($e->getMessage())->toStartWith('no');
    });
});

it('is the running test to test() with no description', function (): void {
    expect(test())->toBe($this);
});
```

`each` asks the next matcher, or a closure, of every item; the first item that does
not hold fails the test.

```php
it('asks each item', function (): void {
    expect([1, 2])->each->toBeInt()->toBeLessThan(3)
        ->and(['a', 'b'])->each(fn (Crucible2\Runner\Expectation $item) => $item->toBeString())
        ->and([1, 2])->each->not->toBe(3);
});

it('fails the first item that does not hold', function (): void {
    expect([1, 'two'])->each->toBeInt();
});
```

`toMatchShape` reads a PHPStan type string as a check: a shape allows keys it does not
name, and a failure names the first place the value stops fitting.

```php
it('matches a shape', function (): void {
    expect(['id' => 3, 'email' => 'a@b', 'tags' => ['x'], 'extra' => true])
        ->toMatchShape('array{id: positive-int, email: non-empty-string, tags: list<string>, note?: string}')
        ->and([1, 2, 3, 4])->toMatchShape('array{int, int, int<1, max>, int<1, max>}')
        ->and(['kind' => 'view', 'rows' => [[1, null]], 'set' => ['a' => null]])
        ->toMatchShape("array{kind: 'table'|'view', rows: non-empty-list<list<mixed>>, set: array<string, ?string>}")
        ->and([new stdClass()])->toMatchShape('non-empty-list<\stdClass>')
        ->and(['at' => 1.5])->toMatchShape('array{at: float|int}')
        ->and(['a' => 1])->not->toMatchShape('array{a: string}');
});

it('fails a shape at the first place it stops fitting', function (): void {
    expect(['id' => 3, 'tags' => ['x', 2]])->toMatchShape('array{id: int, tags: list<string>}');
});

it('fails a shape missing a key it names', function (): void {
    expect(['id' => 3])->toMatchShape('array{id: int, email: non-empty-string}');
});
```

A test is judged risky only after its teardown, which may assert: Laravel counts a
Mockery expectation there.

```php
describe('asserted after', function (): void {
    afterEach(function (): void {
        expect(true)->toBeTrue();
    });

    it('is not risky when its teardown asserts', function (): void {});
});

```

A file or a scope adds a matcher with `expect()->extend()`: inside it `$this` is the
expectation, and what it expects of `$this->value` is the matcher's verdict. An added matcher
answers before the value's own methods, and the chain goes on after it.

```php
expect()->extend('toBeEven', function (): void {
    expect($this->value % 2, "{$this->value} is odd")->toBe(0);
});

it('takes a matcher a file adds', function (): void {
    expect(4)->toBeEven()->toBe(4);
});

it('fails as the added matcher fails', function (): void {
    expect(3)->toBeEven();
});

it('refuses to turn an added matcher around', function (): void {
    expect(3)->not->toBeEven();
});

it('reaches a method the value answers through __call', function (): void {
    $proxy = new class {
        public function __call(string $name, array $arguments): string
        {
            return "{$name} answered";
        }
    };
    expect($proxy)->toBeObject()->content()->toBe('content answered');
});

it('decodes JSON and expects what it holds', function (): void {
    expect('{"state": {"done": true}}')->json()->state->done->toBeTrue();
});

it('reads json() as the matcher, never as the value\'s own method', function (): void {
    $reply = new class {
        public function json(string $path): string
        {
            return $path;
        }
    };
    expect($reply)->json('detail')->toBe('detail');
});

```

A Pest file's `->depends()`, read as Pest means it: the test runs after the tests it names,
which are above it, and gets what each returned, after its own dataset row. When one of them
did not pass, it is skipped and says which. Crucible's own steps are headings
(`Steps.crucible.md`).

```php
it('opens a note', function (): string {
    expect(true)->toBeTrue();

    return 'note';
});

it('tags the note', function (string $note): string {
    expect($note)->toBe('note');

    return $note . '+tag';
})->depends('it opens a note');

it('reads both steps', function (string $opened, string $tagged): void {
    expect([$opened, $tagged])->toBe(['note', 'note+tag']);
})->depends('it opens a note', 'it tags the note');

it('takes its row before the step', function (int $n, string $note): void {
    expect([$n, $note])->toBe([1, 'note']);
})->with([1])->depends('it opens a note');

describe('a block', function (): void {
    it('starts', function (): int {
        expect(true)->toBeTrue();

        return 7;
    });

    it('goes on from its own block', function (int $seven): void {
        expect($seven)->toBe(7);
    })->depends('it starts');
});

it('waits on a step that failed', function (): void {
    expect(true)->toBeTrue();
})->depends('it opens a note', 'it fails');

it('names a step that is not above it', function (): void {
    expect(true)->toBeTrue();
})->depends('it comes later');

it('names a step with rows', function (): void {
    expect(true)->toBeTrue();
})->depends('it reads a list');
```

`eventually` asks the matcher again, reading the closure anew, until it holds or the time
runs out; then it fails with the last answer.

```php
it('waits until it holds', function (): void {
    $tries = 0;
    expect(function () use (&$tries): int {
        return ++$tries;
    })->eventually(1)->toBe(3)
        ->and($tries)->toBe(3);
    expect(fn (): array => ['a'])->eventually(1)->not->toBeEmpty();
});

it('fails with the last answer when the time runs out', function (): void {
    expect(fn (): int => 1)->eventually(0.05)->toBe(2);
});

it('waits on a closure alone', function (): void {
    expect(1)->eventually(1)->toBe(1);
});
```

A wait can name a path whose change wakes it, a file or a folder. With no crucible there
to watch it, the wait asks again on its own clock.

```php
it('waits on a path with no one to watch it', function (): void {
    $tries = 0;
    expect(function () use (&$tries): int {
        return ++$tries;
    })->eventually(1, changes: __DIR__)->toBe(2);
});
```

An arch rule reads the run's declared source, here the fixture's `src`, and never loads it.
A bare namespace is a prefix, `*` matches one segment, and a reference counts only when it
names a class in the source.

```php
arch('only the Wiki module uses the Wiki module')
    ->expect('Fixture\Modules\Wiki')
    ->toOnlyBeUsedIn('Fixture\Modules\Wiki');

arch('the Wiki module is used inside the modules')
    ->expect('Fixture\Modules\Wiki')
    ->toOnlyBeUsedIn('Fixture\Modules');

arch('a name spelled like a class is no use of it')
    ->expect('Fixture\Modules\Chat\Room')
    ->toOnlyBeUsedIn('Fixture\Modules\Chat\Handlers', 'Fixture\Modules\Chat\Lobby');

arch('a grouped import is a use')
    ->expect('Fixture\Modules\Chat\Topic')
    ->toOnlyBeUsedIn('Fixture\Modules\Wiki');

arch('the Wiki module declares strict types')
    ->expect('Fixture\Modules\Wiki')
    ->toUseStrictTypes();

arch('every module declares strict types')
    ->expect('Fixture\Modules')
    ->toUseStrictTypes();

arch('the Wiki handlers are final')
    ->expect('Fixture\Modules\Wiki\*')
    ->toBeFinal();

arch('every handler is final')
    ->expect('Fixture\Modules\*\Handlers\*')
    ->toBeFinal();

arch('a rule about no class')
    ->expect('Fixture\Nowhere')
    ->toBeFinal();

arch('a rule with no expectation')
    ->expect('Fixture\Modules');

arch('a rule crucible does not judge')
    ->expect('Fixture\Modules')
    ->toHaveSuffix('Handler');
```
