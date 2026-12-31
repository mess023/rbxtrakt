/**
 * Five stars to rate a track with: the information panel's, and the players'.
 *
 * Clicking the star already set clears the rating, which is how rekordbox
 * behaves and the only way to get back to none.
 */
import { RatingStar } from "./RatingStar";
import styles from "./RatingStar.module.css";

export function RatingStars({ rating, onRate, className, starClassName }: {
  rating: number;
  /** Absent, the stars are drawn and cannot be pressed. */
  onRate: ((stars: number) => void) | undefined;
  className?: string | undefined;
  /** Sets the stars' height. */
  starClassName?: string | undefined;
}) {
  return (
    <span className={className} role="radiogroup" aria-label="Rating">
      {[1, 2, 3, 4, 5].map((star) => (
        <button
          key={star}
          type="button"
          className={styles.button}
          role="radio"
          aria-checked={rating === star}
          aria-label={`${star} of 5`}
          disabled={!onRate}
          onClick={() => onRate?.(rating === star ? 0 : star)}
        >
          <RatingStar lit={star <= rating} className={starClassName} />
        </button>
      ))}
    </span>
  );
}
