# Steps

A heading that starts with `Step` makes a step of the tests under it, down to the next
heading. The steps of a file run in the order they are written, and a step's tests run only
once every test of the step above it passed; otherwise they are skipped, naming that step.
A test under any other heading, or above the first, is no step and runs on its own.

What one step makes, the next reads: the file's code is one scope, so a variable it declares
is shared by every test that captures it.

```php
declare(strict_types=1);

$note = null;

it('runs before any step', function (): void {
    expect(true)->toBeTrue();
});
```

## Step 1: open a note

```php
it('opens the note', function () use (&$note): void {
    $note = 'note';
    expect($note)->toBe('note');
});
```

## Step 2: tag it

```php
it('tags the note', function () use (&$note): void {
    $note .= '+tag';
    expect($note)->toBe('note+tag');
});

it('checks the tag twice', function () use (&$note): void {
    expect($note)->toEndWith('+tag');
});
```

## Step 3: read it back

```php
it('reads the tagged note', function () use (&$note): void {
    expect($note)->toBe('note+tag');
});

it('fails while reading', function (): void {
    expect(1)->toBe(2);
});
```

## Step 4: share it

```php
it('shares the note', function (): void {
    expect(true)->toBeTrue();
});
```

## Step 5: archive it

```php
it('archives the note', function (): void {
    expect(true)->toBeTrue();
});
```

## Notes

```php
it('runs under a plain heading', function (): void {
    expect(true)->toBeTrue();
});
```
